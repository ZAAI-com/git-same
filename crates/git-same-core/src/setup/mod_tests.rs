use super::*;

fn sample_check(name: &str, passed: bool, critical: bool) -> crate::checks::CheckResult {
    crate::checks::CheckResult {
        name: name.to_string(),
        passed,
        message: "ok".to_string(),
        suggestion: None,
        critical,
    }
}

#[test]
fn maybe_start_requirements_checks_sets_expected_state() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    assert_eq!(state.step, SetupStep::Requirements);
    assert!(!state.checks_triggered);
    assert!(!state.checks_loading);

    assert!(maybe_start_requirements_checks(&mut state));
    assert!(state.checks_triggered);
    assert!(state.checks_loading);
    assert_eq!(
        state.config_path_display,
        crate::config::Config::default_path()
            .ok()
            .map(|p| p.display().to_string())
    );
}

#[test]
fn maybe_start_requirements_checks_noops_when_not_requirements_or_already_triggered() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.step = SetupStep::SelectProvider;
    assert!(!maybe_start_requirements_checks(&mut state));
    assert!(!state.checks_triggered);
    assert!(!state.checks_loading);

    state.step = SetupStep::Requirements;
    state.checks_triggered = true;
    assert!(!maybe_start_requirements_checks(&mut state));
    assert!(state.checks_triggered);
}

#[test]
fn apply_requirements_check_results_updates_state_and_clears_loading() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.checks_loading = true;
    state.check_results = vec![sample_check("old", false, true)];

    let results = vec![
        sample_check("Git", true, true),
        sample_check("SSH GitHub", false, false),
    ];
    apply_requirements_check_results(&mut state, results);

    assert!(!state.checks_loading);
    assert_eq!(state.check_results.len(), 2);
    assert_eq!(state.check_results[0].name, "Git");
    assert!(state.check_results[0].passed);
    assert_eq!(state.check_results[1].name, "SSH GitHub");
    assert!(!state.check_results[1].passed);
}

#[tokio::test]
async fn standalone_requirements_step_auto_runs_checks_end_to_end() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    assert_eq!(state.step, SetupStep::Requirements);
    assert!(state.check_results.is_empty());
    assert!(!state.checks_loading);

    assert!(maybe_start_requirements_checks(&mut state));
    run_requirements_checks(&mut state).await;

    assert!(state.checks_triggered);
    assert!(!state.checks_loading);
    assert!(!state.check_results.is_empty());
    assert_eq!(state.step, SetupStep::Requirements);
}

#[test]
fn workspace_with_selected_orgs_replaces_only_orgs() {
    let mut ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws"));
    ws.orgs = vec!["old".to_string()];
    ws.username = "me".to_string();
    ws.last_synced = Some("2026-10-19T14:18:18+00:00".to_string());
    ws.filters.include_forks = true;

    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(vec![
        OrgEntry {
            name: "new".to_string(),
            repo_count: 1,
            selected: true,
        },
        OrgEntry {
            name: "old".to_string(),
            repo_count: 1,
            selected: true,
        },
    ]);
    state.orgs[0].selected = true; // tick "new"

    let updated = workspace_with_selected_orgs(&state).unwrap();
    assert_eq!(updated.orgs, vec!["new", "old"]);
    assert_eq!(updated.username, "me");
    assert_eq!(
        updated.last_synced.as_deref(),
        Some("2026-10-19T14:18:18+00:00")
    );
    assert!(updated.filters.include_forks);
}

#[test]
fn workspace_with_selected_orgs_rejects_empty_selection_and_non_edit_state() {
    let mut ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws"));
    ws.orgs = vec!["old".to_string()];
    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(vec![discovered("old")]);
    state.orgs[0].selected = false;
    assert!(workspace_with_selected_orgs(&state).is_err());

    let state = SetupState::new("~/Git-Same/GitHub");
    assert!(workspace_with_selected_orgs(&state).is_err());
}

fn discovered(name: &str) -> OrgEntry {
    OrgEntry {
        name: name.to_string(),
        repo_count: 1,
        selected: true,
    }
}

fn all_orgs_edit(discovered_orgs: Vec<OrgEntry>) -> SetupState {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws"));
    assert!(ws.orgs.is_empty(), "an empty org list means every org");
    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(discovered_orgs);
    state
}

#[test]
fn empty_org_list_stays_all_when_everything_stays_selected() {
    let state = all_orgs_edit(vec![discovered("a"), discovered("b")]);
    let updated = workspace_with_selected_orgs(&state).unwrap();
    assert!(
        updated.orgs.is_empty(),
        "saving without changes must not freeze today's orgs"
    );

    // A user with only personal repos has no orgs to pick from.
    let state = all_orgs_edit(Vec::new());
    assert!(workspace_with_selected_orgs(&state)
        .unwrap()
        .orgs
        .is_empty());
}

#[test]
fn empty_org_list_becomes_explicit_after_deselecting_one() {
    let mut state = all_orgs_edit(vec![discovered("a"), discovered("b")]);
    state.orgs[1].selected = false;
    let updated = workspace_with_selected_orgs(&state).unwrap();
    assert_eq!(updated.orgs, vec!["a"]);

    for org in &mut state.orgs {
        org.selected = false;
    }
    assert!(workspace_with_selected_orgs(&state).is_err());
}

/// A registered workspace on disk with `orgs = ["old"]`, plus the global
/// config file it is registered in.
fn saved_workspace(dir: &std::path::Path) -> (WorkspaceConfig, std::path::PathBuf) {
    let global = dir.join("config.toml");
    std::fs::write(&global, "").unwrap();
    let root = dir.join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let mut ws = WorkspaceConfig::new_from_root(&root);
    ws.orgs = vec!["old".to_string()];
    WorkspaceStore::save_with_registry_config_path(&ws, &global).unwrap();
    (ws, global)
}

fn write_cache_file(root: &std::path::Path) -> std::path::PathBuf {
    let cache = WorkspaceManager::cache_path(root);
    std::fs::write(&cache, "{}").unwrap();
    cache
}

#[test]
fn save_workspace_orgs_keeps_what_changed_on_disk_since_the_picker_opened() {
    let tmp = tempfile::tempdir().unwrap();
    let (ws, global) = saved_workspace(tmp.path());
    let root = ws.root_path.clone();

    // The picker opens on a snapshot and the user ticks "new".
    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(vec![discovered("new"), discovered("old")]);
    state.orgs[0].selected = true;

    // Meanwhile a sync finishes and stamps the workspace.
    let mut on_disk = WorkspaceStore::load(&root).unwrap();
    on_disk.last_synced = Some("2026-12-06T10:00:00+00:00".to_string());
    WorkspaceStore::save_with_registry_config_path(&on_disk, &global).unwrap();
    let cache = write_cache_file(&root);

    save_workspace_orgs_at(&state, &global).unwrap();

    let saved = WorkspaceStore::load(&root).unwrap();
    assert_eq!(saved.orgs, vec!["new", "old"]);
    assert_eq!(
        saved.last_synced.as_deref(),
        Some("2026-12-06T10:00:00+00:00"),
        "the sync's stamp must survive the org edit"
    );
    assert!(!cache.exists(), "a changed selection drops the cache");
}

/// An org edit of `ws` in which the user ticks "new" next to "old".
fn edit_adding_new_org(ws: WorkspaceConfig) -> SetupState {
    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(vec![discovered("new"), discovered("old")]);
    state.orgs[0].selected = true;
    state
}

#[test]
fn save_workspace_orgs_writes_the_snapshot_when_the_workspace_no_longer_loads() {
    let tmp = tempfile::tempdir().unwrap();
    let (ws, global) = saved_workspace(tmp.path());
    let root = ws.root_path.clone();
    let state = edit_adding_new_org(ws);

    // While the picker is open the workspace config is damaged and its
    // registration is lost.
    let config = WorkspaceManager::dot_dir(&root).join("config.toml");
    std::fs::write(&config, "orgs = [").unwrap();
    std::fs::write(&global, "").unwrap();
    assert!(WorkspaceStore::load(&root).is_err());

    save_workspace_orgs_at(&state, &global).unwrap();

    let saved = WorkspaceStore::load(&root).unwrap();
    assert_eq!(saved.orgs, vec!["new", "old"]);
    assert_eq!(
        Config::load_from(&global).unwrap().workspaces.len(),
        1,
        "the workspace is registered again"
    );
}

/// Makes a folder read-only until dropped, so a temp dir can be removed.
#[cfg(unix)]
struct ReadOnlyDir(std::path::PathBuf);

#[cfg(unix)]
impl ReadOnlyDir {
    fn new(dir: &std::path::Path) -> Self {
        use std::os::unix::fs::PermissionsExt;
        std::fs::set_permissions(dir, std::fs::Permissions::from_mode(0o555)).unwrap();
        Self(dir.to_path_buf())
    }
}

#[cfg(unix)]
impl Drop for ReadOnlyDir {
    fn drop(&mut self) {
        use std::os::unix::fs::PermissionsExt;
        let _ = std::fs::set_permissions(&self.0, std::fs::Permissions::from_mode(0o755));
    }
}

#[cfg(unix)]
#[test]
fn save_workspace_orgs_returns_a_failed_write_and_keeps_the_file() {
    let tmp = tempfile::tempdir().unwrap();
    let (ws, global) = saved_workspace(tmp.path());
    let root = ws.root_path.clone();
    let state = edit_adding_new_org(ws);

    // The workspace still loads, but its folder cannot be written.
    let dot_dir = WorkspaceManager::dot_dir(&root);
    let config = dot_dir.join("config.toml");
    let before = std::fs::read_to_string(&config).unwrap();
    let _read_only = ReadOnlyDir::new(&dot_dir);
    let probe = dot_dir.join("probe");
    if std::fs::write(&probe, "").is_ok() {
        // Root ignores the permission bits, so there is no write to fail.
        let _ = std::fs::remove_file(&probe);
        return;
    }

    let result = save_workspace_orgs_at(&state, &global);

    assert!(result.is_err(), "the failed write is the result");
    assert_eq!(std::fs::read_to_string(&config).unwrap(), before);
    assert_eq!(WorkspaceStore::load(&root).unwrap().orgs, vec!["old"]);
}

#[test]
fn save_workspace_orgs_writes_nothing_when_the_selection_is_unchanged() {
    let tmp = tempfile::tempdir().unwrap();
    let (ws, global) = saved_workspace(tmp.path());
    let root = ws.root_path.clone();

    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(vec![discovered("new"), discovered("old")]);

    // Another editor replaces the orgs while the picker is open.
    let mut on_disk = WorkspaceStore::load(&root).unwrap();
    on_disk.orgs = vec!["other".to_string()];
    WorkspaceStore::save_with_registry_config_path(&on_disk, &global).unwrap();
    let cache = write_cache_file(&root);

    save_workspace_orgs_at(&state, &global).unwrap();

    assert_eq!(WorkspaceStore::load(&root).unwrap().orgs, vec!["other"]);
    assert!(cache.exists(), "nothing changed, so the cache stays");
}

#[test]
fn save_workspace_orgs_ignores_the_order_of_an_unchanged_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let (mut ws, global) = saved_workspace(tmp.path());
    let root = ws.root_path.clone();
    // Written by hand, so not in the picker's alphabetical order.
    ws.orgs = vec!["zeta".to_string(), "alpha".to_string()];
    WorkspaceStore::save_with_registry_config_path(&ws, &global).unwrap();
    let cache = write_cache_file(&root);

    let mut state = SetupState::for_org_edit(ws, "token".to_string(), None);
    state.apply_discovered_orgs(vec![discovered("alpha"), discovered("zeta")]);
    assert_eq!(state.selected_orgs(), vec!["alpha", "zeta"]);

    save_workspace_orgs_at(&state, &global).unwrap();

    assert_eq!(
        WorkspaceStore::load(&root).unwrap().orgs,
        vec!["zeta", "alpha"],
        "an unchanged selection must not rewrite the config"
    );
    assert!(cache.exists(), "the same orgs keep their discovery cache");
}

#[test]
fn prepare_org_save_asks_only_for_a_changed_selection() {
    let tmp = tempfile::tempdir().unwrap();
    let (ws, _global) = saved_workspace(tmp.path());

    // Unchanged, also when listed in another order: no write at all.
    let mut state = SetupState::for_org_edit(ws.clone(), "token".to_string(), None);
    state.apply_discovered_orgs(vec![discovered("old")]);
    assert!(prepare_org_save(&state).unwrap().is_none());

    let state = edit_adding_new_org(ws.clone());
    match prepare_org_save(&state).unwrap() {
        Some(SetupSave::Orgs { selected }) => {
            assert_eq!(selected.orgs, vec!["new", "old"]);
            assert_eq!(selected.root_path, ws.root_path);
        }
        other => panic!("expected an org save, got {other:?}"),
    }

    let mut state = edit_adding_new_org(ws);
    for org in &mut state.orgs {
        org.selected = false;
    }
    assert!(prepare_org_save(&state).is_err());
}

#[test]
fn prepare_workspace_save_copies_what_the_write_needs() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.username = Some("octocat".to_string());
    state.orgs = vec![discovered("acme"), discovered("labs")];
    state.orgs[1].selected = false;

    match prepare_workspace_save(&state) {
        SetupSave::Workspace {
            base_path,
            provider,
            username,
            orgs,
        } => {
            assert_eq!(base_path, "~/Git-Same/GitHub");
            assert_eq!(provider.kind, state.selected_provider());
            assert_eq!(username, "octocat");
            assert_eq!(orgs, vec!["acme"]);
        }
        other => panic!("expected a workspace save, got {other:?}"),
    }
}

#[test]
fn write_setup_save_creates_and_registers_a_new_workspace() {
    let tmp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfigDir::to(tmp.path());
    std::fs::write(
        tmp.path().join("config.toml"),
        "[ui]\ncustom_folder_icon = false\n",
    )
    .unwrap();
    let root = tmp.path().join("new-ws");

    write_setup_save(SetupSave::Workspace {
        base_path: root.to_string_lossy().into_owned(),
        provider: WorkspaceProvider::default(),
        username: "octocat".to_string(),
        orgs: vec!["acme".to_string()],
    })
    .unwrap();

    let saved = WorkspaceStore::load(&root).unwrap();
    assert_eq!(saved.username, "octocat");
    assert_eq!(saved.orgs, vec!["acme"]);
    let global = Config::load().unwrap();
    assert_eq!(global.workspaces.len(), 1);
    assert!(
        tmp.path().join("config.lock").exists(),
        "written under the lock"
    );
}

#[test]
fn write_setup_save_of_an_org_edit_keeps_the_disk_state_and_drops_the_cache() {
    let tmp = tempfile::tempdir().unwrap();
    let _config = crate::test_support::RedirectedConfigDir::to(tmp.path());
    let (ws, _global) = saved_workspace(tmp.path());
    let root = ws.root_path.clone();
    let state = edit_adding_new_org(ws);
    WorkspaceStore::update(&root, |on_disk| {
        on_disk.last_synced = Some("2026-12-06T10:00:00+00:00".to_string());
    })
    .unwrap();
    let cache = write_cache_file(&root);

    let save = prepare_org_save(&state)
        .unwrap()
        .expect("a changed selection");
    write_setup_save(save).unwrap();

    let saved = WorkspaceStore::load(&root).unwrap();
    assert_eq!(saved.orgs, vec!["new", "old"]);
    assert_eq!(
        saved.last_synced.as_deref(),
        Some("2026-12-06T10:00:00+00:00")
    );
    assert!(
        !cache.exists(),
        "the cache invalidation is part of the save"
    );
}
