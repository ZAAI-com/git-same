use super::*;

#[test]
fn dot_dir_is_derived_from_workspace_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("my-workspace");
    std::fs::create_dir_all(&root).unwrap();
    let dot_dir = WorkspaceManager::dot_dir(&root);
    assert_eq!(dot_dir, root.join(".git-same"));
}

#[test]
fn cache_path_is_inside_dot_dir() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("my-workspace");
    std::fs::create_dir_all(&root).unwrap();
    let cache = WorkspaceManager::cache_path(&root);
    assert_eq!(cache, root.join(".git-same/cache.json"));
}

#[test]
fn sync_history_path_is_inside_dot_dir() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("my-workspace");
    std::fs::create_dir_all(&root).unwrap();
    let hist = WorkspaceManager::sync_history_path(&root);
    assert_eq!(hist, root.join(".git-same/sync-history.json"));
}

#[test]
fn stamp_last_synced_keeps_an_edit_made_while_the_sync_ran() {
    let temp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfigDir::to(temp.path());
    let global = temp.path().join("config.toml");
    std::fs::write(&global, super::super::parser::Config::default_toml()).unwrap();
    let root = temp.path().join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let mut started_with = WorkspaceConfig::new_from_root(&root);
    started_with.orgs = vec!["acme".to_string()];
    WorkspaceStore::save_with_registry_config_path(&started_with, &global).unwrap();

    // 10:01, while the sync runs: another process adds an org.
    WorkspaceStore::update(&root, |ws| ws.orgs.push("acme-labs".to_string())).unwrap();

    // 10:03, the sync ends. It still holds `started_with`.
    let stamp = "2026-12-06T10:03:00+00:00";
    let saved = WorkspaceManager::stamp_last_synced(&started_with.root_path, stamp).unwrap();

    assert_eq!(saved.orgs, vec!["acme", "acme-labs"]);
    let on_disk = WorkspaceManager::load(&root).unwrap();
    assert_eq!(on_disk.orgs, vec!["acme", "acme-labs"]);
    assert_eq!(on_disk.last_synced.as_deref(), Some(stamp));
}

#[test]
fn stamp_last_synced_fails_for_a_workspace_that_is_gone() {
    let temp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfigDir::to(temp.path());
    let result = WorkspaceManager::stamp_last_synced(&temp.path().join("gone"), "now");
    assert!(result.is_err());
}
