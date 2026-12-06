use crate::config::{FilterOptions, WorkspaceProvider};
use crate::types::OwnedRepo;
use anyhow::{Context, Result};
use serde::{Deserialize, Serialize};
use std::collections::{BTreeSet, HashMap};
use std::fs;
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime, UNIX_EPOCH};
use tracing::{debug, warn};

/// Default cache TTL (1 hour)
const DEFAULT_CACHE_TTL: Duration = Duration::from_secs(3600);

/// Current cache format version.
/// Increment this when making breaking changes to the cache format.
///
/// Version 2 added [`DiscoveryInputs`].
pub const CACHE_VERSION: u32 = 2;

/// What a discovery was run with.
///
/// The cache holds only the repos found under these inputs, so it can only
/// answer for the same ones: a cache discovered with `orgs = ["acme"]` knows
/// nothing about an `acme-labs` that was added later, and one discovered
/// without forks holds no forks. Orgs and exclusions compare as sets, so
/// their order in the config does not matter.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
pub struct DiscoveryInputs {
    /// Provider slug, such as `github`.
    pub provider: String,
    /// API base URL of a self-hosted provider; `None` for the default host.
    pub api_url: Option<String>,
    /// Org filter. Empty means every org.
    pub orgs: BTreeSet<String>,
    /// Whether archived repositories were included.
    pub include_archived: bool,
    /// Whether forks were included.
    pub include_forks: bool,
    /// Repositories left out by full name.
    pub exclude_repos: BTreeSet<String>,
}

impl DiscoveryInputs {
    /// The inputs of a discovery against `provider` with the effective
    /// `filters` (the workspace's orgs and exclusions already applied).
    pub fn new(provider: &WorkspaceProvider, filters: &FilterOptions) -> Self {
        Self {
            provider: provider.kind.slug().to_string(),
            api_url: provider.api_url.clone(),
            orgs: filters.orgs.iter().cloned().collect(),
            include_archived: filters.include_archived,
            include_forks: filters.include_forks,
            exclude_repos: filters.exclude_repos.iter().cloned().collect(),
        }
    }
}

/// The format version a cache file says it was written with, or `None` when
/// the file is not a JSON object. A file without a version is version 0.
fn cache_format_version(content: &str) -> Option<u32> {
    #[derive(Deserialize)]
    struct Header {
        #[serde(default)]
        version: u32,
    }
    serde_json::from_str::<Header>(content)
        .ok()
        .map(|header| header.version)
}

/// Discovery cache data.
#[derive(Debug, Clone, Serialize, Deserialize)]
pub struct DiscoveryCache {
    /// Cache format version for forward compatibility.
    /// If missing during deserialization, defaults to 0 (pre-versioned cache).
    #[serde(default)]
    pub version: u32,

    /// When the discovery was last performed (Unix timestamp).
    pub last_discovery: u64,

    /// Username or identifier.
    pub username: String,

    /// What this discovery was run with. See [`CacheManager::load_for`].
    pub inputs: DiscoveryInputs,

    /// List of organization names.
    pub orgs: Vec<String>,

    /// Total number of repositories discovered.
    pub repo_count: usize,

    /// Cached repositories by provider.
    pub repos: HashMap<String, Vec<OwnedRepo>>,
}

impl DiscoveryCache {
    /// Create a new cache entry.
    pub fn new(
        username: String,
        inputs: DiscoveryInputs,
        repos: HashMap<String, Vec<OwnedRepo>>,
    ) -> Self {
        let orgs: Vec<String> = repos
            .values()
            .flat_map(|r| r.iter().map(|owned| owned.owner.clone()))
            .collect::<std::collections::HashSet<_>>()
            .into_iter()
            .collect();

        let repo_count = repos.values().map(|r| r.len()).sum();

        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        debug!(
            version = CACHE_VERSION,
            repo_count,
            org_count = orgs.len(),
            "Creating new discovery cache"
        );

        Self {
            version: CACHE_VERSION,
            last_discovery: now,
            username,
            inputs,
            orgs,
            repo_count,
            repos,
        }
    }

    /// Whether this cache can stand in for a discovery run as `account`.
    ///
    /// What a discovery finds depends on who asks, so a cache written under
    /// one account is not reused under another. Where either side is unknown
    /// (the login could not be read), the cache is taken as it is.
    pub fn was_discovered_as(&self, account: Option<&str>) -> bool {
        match account {
            Some(account) if !self.username.is_empty() => self.username == account,
            _ => true,
        }
    }

    /// Check if this cache is compatible with the current version.
    pub fn is_compatible(&self) -> bool {
        self.version == CACHE_VERSION
    }

    /// Check if the cache is still valid.
    pub fn is_valid(&self, ttl: Duration) -> bool {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        if now < self.last_discovery {
            return false;
        }

        let age = now - self.last_discovery;
        age < ttl.as_secs()
    }

    /// Get the age of the cache in seconds.
    pub fn age_secs(&self) -> u64 {
        let now = SystemTime::now()
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
            .as_secs();

        now.saturating_sub(self.last_discovery)
    }
}

/// Discovery cache manager.
pub struct CacheManager {
    cache_path: PathBuf,
    ttl: Duration,
}

impl CacheManager {
    /// Create a cache manager for a specific workspace root path.
    ///
    /// Cache is persisted at `<workspace-root>/.git-same/cache.json`.
    pub fn for_workspace(root: &Path) -> Result<Self> {
        let cache_path = crate::config::WorkspaceStore::cache_path(root);
        Ok(Self {
            cache_path,
            ttl: DEFAULT_CACHE_TTL,
        })
    }

    /// Create a cache manager with a custom path.
    pub fn with_path(cache_path: PathBuf) -> Self {
        Self {
            cache_path,
            ttl: DEFAULT_CACHE_TTL,
        }
    }

    /// Create a cache manager with a custom TTL.
    pub fn with_ttl(mut self, ttl: Duration) -> Self {
        self.ttl = ttl;
        self
    }

    /// Load the cache if it is valid and was discovered with `inputs`.
    ///
    /// This is the loader for anything that acts on the cached repos. A cache
    /// from other inputs is ignored: it is not wrong, it just answers a
    /// different question, and the caller rediscovers. That also covers a
    /// config edited by hand and a discovery that was still running when the
    /// config changed, neither of which can invalidate the cache themselves.
    pub fn load_for(&self, inputs: &DiscoveryInputs) -> Result<Option<DiscoveryCache>> {
        let Some(cache) = self.load()? else {
            return Ok(None);
        };
        if &cache.inputs != inputs {
            debug!(
                path = %self.cache_path.display(),
                "Cache was discovered with other inputs, ignoring it"
            );
            return Ok(None);
        }
        Ok(Some(cache))
    }

    /// Load the cache if it exists and is valid, whatever it was discovered
    /// with. Use [`CacheManager::load_for`] to act on the repos.
    pub fn load(&self) -> Result<Option<DiscoveryCache>> {
        if !self.cache_path.exists() {
            debug!(path = %self.cache_path.display(), "Cache file does not exist");
            return Ok(None);
        }

        let content = match fs::read_to_string(&self.cache_path) {
            Ok(content) => content,
            Err(err) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %err,
                    "Cache file unreadable, ignoring cache"
                );
                return Ok(None);
            }
        };
        // The version is checked before the rest is parsed: a cache written by
        // another release is expected after an upgrade, lacks fields this
        // format requires, and is no reason to warn anyone.
        if let Some(version) = cache_format_version(&content) {
            if version != CACHE_VERSION {
                debug!(
                    cache_version = version,
                    current_version = CACHE_VERSION,
                    "Cache is from another format version, ignoring it"
                );
                return Ok(None);
            }
        }
        let cache: DiscoveryCache = match serde_json::from_str(&content) {
            Ok(cache) => cache,
            Err(err) => {
                warn!(
                    path = %self.cache_path.display(),
                    error = %err,
                    "Cache file malformed, ignoring cache"
                );
                return Ok(None);
            }
        };

        if cache.is_valid(self.ttl) {
            debug!(
                age_secs = cache.age_secs(),
                repo_count = cache.repo_count,
                "Loaded valid cache"
            );
            Ok(Some(cache))
        } else {
            debug!(age_secs = cache.age_secs(), "Cache expired");
            Ok(None)
        }
    }

    /// Save the cache to disk.
    pub fn save(&self, cache: &DiscoveryCache) -> Result<()> {
        if let Some(parent) = self.cache_path.parent() {
            fs::create_dir_all(parent).context("Failed to create cache directory")?;
        }

        let json = serde_json::to_string_pretty(cache).context("Failed to serialize cache")?;
        fs::write(&self.cache_path, &json).context("Failed to write cache file")?;

        debug!(
            path = %self.cache_path.display(),
            version = cache.version,
            repo_count = cache.repo_count,
            bytes = json.len(),
            "Saved cache to disk"
        );

        Ok(())
    }

    /// Clear the cache file.
    pub fn clear(&self) -> Result<()> {
        if self.cache_path.exists() {
            fs::remove_file(&self.cache_path).context("Failed to remove cache file")?;
        }
        Ok(())
    }

    /// Get the cache path.
    pub fn path(&self) -> &Path {
        &self.cache_path
    }
}

/// Drop a workspace's discovery cache after its org selection changed.
///
/// The cache holds only repos found under the old orgs, so a sync that reused
/// it would never see a newly added org. Best effort: the workspace is already
/// saved when this runs, so a failure is logged and the stale cache simply
/// expires with its TTL.
pub fn invalidate_workspace_cache(root: &Path) {
    let cleared = CacheManager::for_workspace(root).and_then(|manager| manager.clear());
    match cleared {
        Ok(()) => debug!(root = %root.display(), "Discovery cache invalidated"),
        Err(e) => warn!(
            root = %root.display(),
            error = %e,
            "Failed to invalidate discovery cache"
        ),
    }
}

#[cfg(test)]
#[path = "discovery_tests.rs"]
mod tests;
