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
