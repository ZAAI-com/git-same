//! Shared sync workflow for CLI and TUI.

use crate::auth::{get_auth_for_provider, AuthResult};
use crate::cache::{CacheManager, DiscoveryCache};
use crate::config::{Config, WorkspaceConfig};
use crate::discovery::DiscoveryOrchestrator;
use crate::errors::{AppError, Result};
use crate::git::{CloneOptions, ShellGit};
use crate::operations::clone::{
    CloneManager, CloneManagerOptions, CloneProgress, CloneResult, MAX_CONCURRENCY, MIN_CONCURRENCY,
};
use crate::operations::sync::{
    LocalRepo, SyncManager, SyncManagerOptions, SyncMode, SyncProgress, SyncResult,
};
use crate::provider::{create_provider, DiscoveryProgress};
use crate::types::{ActionPlan, OpSummary, OwnedRepo};
use std::collections::{HashMap, HashSet};
use std::path::PathBuf;
use std::sync::Arc;
use tracing::warn;

/// Request data used to prepare a workspace sync plan.
pub struct SyncWorkspaceRequest<'a> {
    pub config: &'a Config,
    pub workspace: &'a WorkspaceConfig,
    pub refresh: bool,
    pub skip_uncommitted: bool,
    pub pull: bool,
    pub concurrency_override: Option<usize>,
    pub create_base_path: bool,
}

/// Prepared sync workflow context.
pub struct PreparedSyncWorkspace {
    pub workspace: WorkspaceConfig,
    pub auth: AuthResult,
    pub repos: Vec<OwnedRepo>,
    pub used_cache: bool,
    pub cache_age_secs: Option<u64>,
    pub base_path: PathBuf,
    pub structure: String,
    pub provider_name: String,
    pub provider_prefer_ssh: bool,
    pub skip_uncommitted: bool,
    pub sync_mode: SyncMode,
    pub requested_concurrency: usize,
    pub effective_concurrency: usize,
    pub plan: ActionPlan,
    pub to_sync: Vec<LocalRepo>,
    pub skipped_sync: Vec<(OwnedRepo, String)>,
    pub clone_options: CloneOptions,
}

impl PreparedSyncWorkspace {
    /// Repositories that neither phase touches, with the reason from planning.
    ///
    /// `skipped_sync` is planned over every discovered repository, so it also
    /// lists each repository that is about to be cloned ("not cloned
    /// locally"). Those are left out here.
    pub fn skipped_at_planning(&self) -> Vec<(&OwnedRepo, &str)> {
        let cloning: HashSet<&str> = self
            .plan
            .to_clone
            .iter()
            .map(|repo| repo.full_name())
            .collect();
        self.skipped_sync
            .iter()
            .filter(|(repo, _)| !cloning.contains(repo.full_name()))
            .map(|(repo, reason)| (repo, reason.as_str()))
            .collect()
    }
}

/// Execution outcome for a prepared sync workflow.
#[derive(Default)]
pub struct SyncExecutionOutcome {
    pub clone_summary: Option<OpSummary>,
    pub clone_results: Vec<CloneResult>,
    pub sync_summary: Option<OpSummary>,
    pub sync_results: Vec<SyncResult>,
}

impl SyncExecutionOutcome {
    /// Assembles an outcome from the clone and fetch phase results.
    pub fn from_phases(
        clone: Option<(OpSummary, Vec<CloneResult>)>,
        fetch: Option<(OpSummary, Vec<SyncResult>)>,
    ) -> Self {
        let mut outcome = Self::default();
        if let Some((summary, results)) = clone {
            outcome.clone_summary = Some(summary);
            outcome.clone_results = results;
        }
        if let Some((summary, results)) = fetch {
            outcome.sync_summary = Some(summary);
            outcome.sync_results = results;
        }
        outcome
    }
}

/// Prepare workspace sync data: authenticate, discover, plan and resolve options.
pub async fn prepare_sync_workspace(
    request: SyncWorkspaceRequest<'_>,
    discovery_progress: &dyn DiscoveryProgress,
) -> Result<PreparedSyncWorkspace> {
    // Authenticate and build provider. The auth path shells out to `gh`, which
    // can stall on network or SSH issues; run it on the blocking pool so the
    // async runtime stays responsive.
    let provider_cfg = request.workspace.provider.clone();
    let auth = tokio::task::spawn_blocking(move || get_auth_for_provider(&provider_cfg))
        .await
        .map_err(|e| AppError::auth(format!("Auth task failed: {}", e)))??;
    let provider = create_provider(&request.workspace.provider, &auth.token)?;

    // Build orchestrator from workspace + global config
    let mut filters = request.workspace.filters.clone();
    if !request.workspace.orgs.is_empty() {
        filters.orgs = request.workspace.orgs.clone();
    }
    filters.exclude_repos = request.workspace.exclude_repos.clone();

    let structure = request
        .workspace
        .structure
        .clone()
        .unwrap_or_else(|| request.config.structure.clone());
    let orchestrator = DiscoveryOrchestrator::new(filters, structure.clone());
    let cache_inputs = orchestrator.cache_inputs(&request.workspace.provider);

    // Discover repos (cache first unless refresh)
    let mut repos = Vec::new();
    let mut used_cache = false;
    let mut cache_age_secs = None;

    if !request.refresh {
        if let Ok(cache_manager) = CacheManager::for_workspace(&request.workspace.root_path) {
            // Discovered with the same inputs, and by the account that asks
            // now: after a `gh auth switch` the other account's cache says
            // nothing about what this one can see.
            let cached = cache_manager
                .load_for(&cache_inputs)
                .ok()
                .flatten()
                .filter(|cache| cache.was_discovered_as(auth.username.as_deref()));
            if let Some(cache) = cached {
                let discovery_options = orchestrator.to_discovery_options();
                used_cache = true;
                cache_age_secs = Some(cache.age_secs());
                for provider_repos in cache.repos.values() {
                    repos.extend(
                        provider_repos
                            .iter()
                            .filter(|owned| {
                                discovery_options.should_include_org(&owned.owner)
                                    && discovery_options.should_include(&owned.repo)
                            })
                            .cloned(),
                    );
                }

                // Surface cached counts through the existing progress interface
                // so callers can keep one rendering path.
                let org_count = repos
                    .iter()
                    .map(|r| r.owner.clone())
                    .collect::<HashSet<_>>()
                    .len();
                discovery_progress.on_orgs_discovered(org_count);
                let mut by_org: HashMap<String, usize> = HashMap::new();
                for repo in &repos {
                    *by_org.entry(repo.owner.clone()).or_insert(0) += 1;
                }
                for (org, count) in by_org {
                    discovery_progress.on_org_complete(&org, count);
                }
            }
        }
    }

    if repos.is_empty() {
        repos = orchestrator
            .discover(provider.as_ref(), discovery_progress)
            .await
            .map_err(AppError::Provider)?;

        if let Ok(cache_manager) = CacheManager::for_workspace(&request.workspace.root_path) {
            let provider_label = request.workspace.provider.kind.slug().to_string();
            let mut repos_by_provider = HashMap::new();
            repos_by_provider.insert(provider_label, repos.clone());
            let cache = DiscoveryCache::new(
                auth.username.clone().unwrap_or_default(),
                cache_inputs,
                repos_by_provider,
            );
            if let Err(e) = cache_manager.save(&cache) {
                warn!(
                    workspace = %request.workspace.root_path.display(),
                    error = %e,
                    "Failed to save discovery cache"
                );
            }
        }
    }

    let base_path = request.workspace.expanded_base_path();
    if !base_path.exists() {
        if request.create_base_path {
            std::fs::create_dir_all(&base_path).map_err(|e| {
                AppError::path(format!(
                    "Failed to create base directory '{}': {}",
                    base_path.display(),
                    e
                ))
            })?;
        } else {
            return Err(AppError::config(format!(
                "Base path does not exist: {}",
                base_path.display()
            )));
        }
    }

    let provider_name = request.workspace.provider.kind.slug().to_string();
    let git = ShellGit::new();
    let plan = orchestrator.plan_clone(&base_path, repos.clone(), &provider_name, &git);
    let (to_sync, skipped_sync) = orchestrator.plan_sync(
        &base_path,
        repos.clone(),
        &provider_name,
        &git,
        request.skip_uncommitted,
    );

    let requested_concurrency = request
        .concurrency_override
        .or(request.workspace.concurrency)
        .unwrap_or(request.config.concurrency);
    let effective_concurrency = requested_concurrency.clamp(MIN_CONCURRENCY, MAX_CONCURRENCY);

    let sync_mode = if request.pull {
        SyncMode::Pull
    } else {
        match request
            .workspace
            .sync_mode
            .unwrap_or(request.config.sync_mode)
        {
            crate::config::SyncMode::Pull => SyncMode::Pull,
            crate::config::SyncMode::Fetch => SyncMode::Fetch,
        }
    };

    let clone_options = CloneOptions {
        depth: request
            .workspace
            .clone_options
            .as_ref()
            .map(|c| c.depth)
            .unwrap_or(request.config.clone.depth),
        branch: request
            .workspace
            .clone_options
            .as_ref()
            .and_then(|c| {
                if c.branch.is_empty() {
                    None
                } else {
                    Some(c.branch.clone())
                }
            })
            .or_else(|| {
                if request.config.clone.branch.is_empty() {
                    None
                } else {
                    Some(request.config.clone.branch.clone())
                }
            }),
        recurse_submodules: request
            .workspace
            .clone_options
            .as_ref()
            .map(|c| c.recurse_submodules)
            .unwrap_or(request.config.clone.recurse_submodules),
    };

    Ok(PreparedSyncWorkspace {
        workspace: request.workspace.clone(),
        auth,
        repos,
        used_cache,
        cache_age_secs,
        base_path,
        structure,
        provider_name,
        provider_prefer_ssh: request.workspace.provider.prefer_ssh,
        skip_uncommitted: request.skip_uncommitted,
        sync_mode,
        requested_concurrency,
        effective_concurrency,
        plan,
        to_sync,
        skipped_sync,
        clone_options,
    })
}

/// Execute clone + sync phases for a prepared workspace plan.
///
/// Runs [`execute_prepared_clone`], then [`execute_prepared_fetch`]. Callers
/// that render per-phase UI (the CLI's progress bars) call the two phases
/// directly instead.
pub async fn execute_prepared_sync(
    prepared: &PreparedSyncWorkspace,
    dry_run: bool,
    clone_progress: Arc<dyn CloneProgress>,
    sync_progress: Arc<dyn SyncProgress>,
) -> SyncExecutionOutcome {
    if dry_run {
        return SyncExecutionOutcome::default();
    }

    let clone = execute_prepared_clone(prepared, clone_progress).await;
    let fetch = execute_prepared_fetch(prepared, sync_progress).await;
    SyncExecutionOutcome::from_phases(clone, fetch)
}

/// Execute the clone phase of a prepared plan.
///
/// Returns `None`, without touching `progress`, when there is nothing to clone.
pub async fn execute_prepared_clone(
    prepared: &PreparedSyncWorkspace,
    progress: Arc<dyn CloneProgress>,
) -> Option<(OpSummary, Vec<CloneResult>)> {
    if prepared.plan.to_clone.is_empty() {
        return None;
    }

    let clone_options = CloneManagerOptions::new()
        .with_concurrency(prepared.effective_concurrency)
        .with_clone_options(prepared.clone_options.clone())
        .with_structure(prepared.structure.clone())
        .with_ssh(prepared.provider_prefer_ssh);

    let manager = CloneManager::new(ShellGit::new(), clone_options);
    let phase = manager
        .clone_repos(
            &prepared.base_path,
            prepared.plan.to_clone.clone(),
            &prepared.provider_name,
            progress,
        )
        .await;
    Some(phase)
}

/// Execute the fetch (or pull) phase of a prepared plan.
///
/// Returns `None`, without touching `progress`, when there is nothing to fetch.
pub async fn execute_prepared_fetch(
    prepared: &PreparedSyncWorkspace,
    progress: Arc<dyn SyncProgress>,
) -> Option<(OpSummary, Vec<SyncResult>)> {
    if prepared.to_sync.is_empty() {
        return None;
    }

    let sync_options = SyncManagerOptions::new()
        .with_concurrency(prepared.effective_concurrency)
        .with_mode(prepared.sync_mode)
        .with_skip_uncommitted(prepared.skip_uncommitted);

    let manager = SyncManager::new(ShellGit::new(), sync_options);
    let phase = manager.sync_repos(prepared.to_sync.clone(), progress).await;
    Some(phase)
}

#[cfg(test)]
#[path = "sync_workspace_tests.rs"]
mod tests;
