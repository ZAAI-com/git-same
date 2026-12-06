use super::*;
use crate::types::Repo;
use std::thread::sleep;
use tempfile::TempDir;

fn create_test_repo(id: u64, name: &str, owner: &str) -> OwnedRepo {
    OwnedRepo {
        owner: owner.to_string(),
        repo: Repo {
            id,
            name: name.to_string(),
            full_name: format!("{}/{}", owner, name),
            ssh_url: format!("git@github.com:{}/{}.git", owner, name),
            clone_url: format!("https://github.com/{}/{}.git", owner, name),
            default_branch: "main".to_string(),
            private: false,
            archived: false,
            fork: false,
            pushed_at: None,
            description: None,
        },
    }
}

/// Inputs of a default github.com discovery limited to `orgs`.
fn inputs(orgs: &[&str]) -> DiscoveryInputs {
    let filters = FilterOptions {
        orgs: orgs.iter().map(|org| org.to_string()).collect(),
        ..FilterOptions::default()
    };
    DiscoveryInputs::new(&WorkspaceProvider::default(), &filters)
}

#[test]
fn test_cache_creation() {
    let mut repos = HashMap::new();
    repos.insert(
        "github".to_string(),
        vec![
            create_test_repo(1, "repo1", "org1"),
            create_test_repo(2, "repo2", "org2"),
        ],
    );

    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    assert_eq!(cache.version, CACHE_VERSION);
    assert_eq!(cache.username, "testuser");
    assert_eq!(cache.repo_count, 2);
    assert_eq!(cache.orgs.len(), 2);
    assert!(cache.orgs.contains(&"org1".to_string()));
    assert!(cache.orgs.contains(&"org2".to_string()));
    assert!(cache.is_compatible());
}

#[test]
fn test_cache_version_compatibility() {
    let repos = HashMap::new();
    let mut cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    assert!(cache.is_compatible());

    cache.version = 0;
    assert!(!cache.is_compatible());

    cache.version = CACHE_VERSION + 1;
    assert!(!cache.is_compatible());
}

#[test]
fn test_cache_validity() {
    let repos = HashMap::new();
    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    assert!(cache.is_valid(Duration::from_secs(3600)));

    sleep(Duration::from_millis(1100));
    assert!(!cache.is_valid(Duration::from_secs(1)));
}

#[test]
fn test_cache_age() {
    let repos = HashMap::new();
    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    sleep(Duration::from_millis(100));
    let age = cache.age_secs();
    assert!(age == 0 || age == 1);
}

#[test]
fn test_cache_save_and_load() {
    let temp_dir = TempDir::new().expect("temp dir");
    let cache_path = temp_dir.path().join("workspace-cache.json");

    let manager = CacheManager::with_path(cache_path.clone());

    let mut repos = HashMap::new();
    repos.insert(
        "github".to_string(),
        vec![create_test_repo(1, "repo1", "org1")],
    );

    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    manager.save(&cache).expect("save cache");
    assert!(cache_path.exists());

    let loaded = manager.load().expect("load cache");
    assert!(loaded.is_some());

    let loaded_cache = loaded.expect("cache exists");
    assert_eq!(loaded_cache.username, "testuser");
    assert_eq!(loaded_cache.repo_count, 1);
}

#[test]
fn test_cache_expiration() {
    let temp_dir = TempDir::new().expect("temp dir");
    let cache_path = temp_dir.path().join("workspace-cache.json");

    let manager = CacheManager::with_path(cache_path.clone()).with_ttl(Duration::from_secs(1));

    let repos = HashMap::new();
    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    manager.save(&cache).expect("save cache");

    let loaded = manager.load().expect("load cache");
    assert!(
        loaded.is_some(),
        "Cache should be valid immediately after save"
    );

    let short_ttl_manager =
        CacheManager::with_path(cache_path.clone()).with_ttl(Duration::from_secs(1));
    sleep(Duration::from_millis(1100));

    let loaded = short_ttl_manager.load().expect("load short ttl cache");
    assert!(
        loaded.is_none(),
        "Cache should be expired after waiting longer than TTL"
    );
}

#[test]
fn test_cache_clear() {
    let temp_dir = TempDir::new().expect("temp dir");
    let cache_path = temp_dir.path().join("workspace-cache.json");

    let manager = CacheManager::with_path(cache_path.clone());

    let repos = HashMap::new();
    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), repos);

    manager.save(&cache).expect("save cache");
    assert!(cache_path.exists());

    manager.clear().expect("clear cache");
    assert!(!cache_path.exists());
}

#[test]
fn test_cache_load_nonexistent() {
    let temp_dir = TempDir::new().expect("temp dir");
    let cache_path = temp_dir.path().join("nonexistent.json");

    let manager = CacheManager::with_path(cache_path);
    let loaded = manager.load().expect("load cache");
    assert!(loaded.is_none());
}

#[test]
fn invalidate_workspace_cache_removes_the_cache_and_tolerates_a_missing_one() {
    let temp_dir = TempDir::new().expect("temp dir");
    let manager = CacheManager::for_workspace(temp_dir.path()).expect("manager");
    let cache = DiscoveryCache::new("testuser".to_string(), inputs(&["org1"]), HashMap::new());
    manager.save(&cache).expect("save cache");
    assert!(manager.path().exists());

    invalidate_workspace_cache(temp_dir.path());
    assert!(!manager.path().exists());

    // Nothing left to remove: still fine.
    invalidate_workspace_cache(temp_dir.path());
    assert!(!manager.path().exists());
}

fn saved_cache(dir: &TempDir, cache_inputs: DiscoveryInputs) -> CacheManager {
    let manager = CacheManager::with_path(dir.path().join("cache.json"));
    let mut repos = HashMap::new();
    repos.insert(
        "github".to_string(),
        vec![create_test_repo(1, "repo1", "org1")],
    );
    let cache = DiscoveryCache::new("testuser".to_string(), cache_inputs, repos);
    manager.save(&cache).expect("save cache");
    manager
}

#[test]
fn load_for_returns_a_cache_discovered_with_the_same_inputs() {
    let temp_dir = TempDir::new().expect("temp dir");
    let manager = saved_cache(&temp_dir, inputs(&["org1", "org2"]));

    // Orgs compare as a set: their order in the config does not matter.
    let loaded = manager.load_for(&inputs(&["org2", "org1"])).expect("load");
    assert_eq!(loaded.expect("same inputs").repo_count, 1);
}

#[test]
fn load_for_ignores_a_cache_discovered_with_other_inputs() {
    let temp_dir = TempDir::new().expect("temp dir");
    let discovered_with = inputs(&["org1"]);
    let manager = saved_cache(&temp_dir, discovered_with.clone());
    let enterprise = WorkspaceProvider {
        api_url: Some("https://github.example.com/api/v3".to_string()),
        ..WorkspaceProvider::default()
    };

    let changed = [
        // An org added by hand: the cache holds none of its repos.
        inputs(&["org1", "org2"]),
        // "Every org" is wider than the one org that was discovered.
        inputs(&[]),
        DiscoveryInputs {
            include_forks: true,
            ..discovered_with.clone()
        },
        DiscoveryInputs {
            include_archived: true,
            ..discovered_with.clone()
        },
        DiscoveryInputs {
            exclude_repos: ["org1/repo1".to_string()].into(),
            ..discovered_with.clone()
        },
        DiscoveryInputs::new(&enterprise, &FilterOptions::default()),
    ];
    for other in changed {
        assert!(
            manager.load_for(&other).expect("load").is_none(),
            "{other:?} must not be answered from a cache for {discovered_with:?}"
        );
    }

    // The file itself is still a valid cache.
    assert!(manager.load().expect("load").is_some());
    assert!(manager.load_for(&discovered_with).expect("load").is_some());
}

#[test]
fn a_cache_written_before_inputs_were_recorded_is_ignored() {
    let temp_dir = TempDir::new().expect("temp dir");
    let manager = CacheManager::with_path(temp_dir.path().join("cache.json"));
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap()
        .as_secs();
    let version_1 = format!(
        r#"{{"version":1,"last_discovery":{now},"username":"testuser","orgs":["org1"],"repo_count":0,"repos":{{}}}}"#
    );
    std::fs::write(manager.path(), version_1).unwrap();

    assert!(manager.load().expect("load").is_none());
    assert!(manager
        .load_for(&inputs(&["org1"]))
        .expect("load")
        .is_none());
}

#[test]
fn the_format_version_is_read_without_parsing_the_rest() {
    // A version 1 file lacks `inputs`, so it does not parse as a whole.
    let version_1 =
        r#"{"version":1,"last_discovery":0,"username":"u","orgs":[],"repo_count":0,"repos":{}}"#;
    assert!(serde_json::from_str::<DiscoveryCache>(version_1).is_err());
    assert_eq!(cache_format_version(version_1), Some(1));

    assert_eq!(cache_format_version(r#"{"last_discovery":0}"#), Some(0));
    assert_eq!(cache_format_version("not json"), None);
}

#[test]
fn a_cache_is_reused_only_by_the_account_that_discovered_it() {
    let cache = DiscoveryCache::new("alice".to_string(), inputs(&["org1"]), HashMap::new());
    assert!(cache.was_discovered_as(Some("alice")));
    assert!(!cache.was_discovered_as(Some("bob")));
    // The current login could not be read: nothing to compare with.
    assert!(cache.was_discovered_as(None));

    // Written without a login: it cannot be held against anyone.
    let unnamed = DiscoveryCache::new(String::new(), inputs(&["org1"]), HashMap::new());
    assert!(unnamed.was_discovered_as(Some("bob")));
}
