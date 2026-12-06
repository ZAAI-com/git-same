use super::*;

#[test]
fn test_new_no_workspaces_shows_setup_wizard() {
    let app = App::new(Config::default(), vec![], false);
    assert_eq!(app.screen, Screen::WorkspaceSetup);
    assert!(app.setup_state.is_some());
    assert!(app.active_workspace.is_none());
    assert!(app.base_path.is_none());
    assert!(
        !app.setup_state
            .as_ref()
            .expect("setup state")
            .is_first_setup
    );
}

#[test]
fn test_new_no_workspaces_uses_config_created_for_first_setup_flag() {
    let app = App::new(Config::default(), vec![], true);
    let setup = app.setup_state.as_ref().expect("setup state");
    assert!(setup.is_first_setup);
}

#[test]
fn test_new_single_workspace_auto_selects() {
    let ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/test"));
    let app = App::new(Config::default(), vec![ws], false);
    assert_eq!(app.screen, Screen::Dashboard);
    assert!(app.active_workspace.is_some());
    assert_eq!(
        app.active_workspace.unwrap().root_path,
        std::path::PathBuf::from("/tmp/test")
    );
    assert!(app.base_path.is_some());
}

#[test]
fn test_new_multiple_no_default_shows_selector() {
    let ws1 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws1"));
    let ws2 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws2"));
    let app = App::new(Config::default(), vec![ws1, ws2], false);
    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.active_workspace.is_none());
}

#[test]
fn test_new_multiple_with_valid_default_auto_selects() {
    let ws1 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws1"));
    let ws2 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws2"));
    let config = Config {
        default_workspace: Some("/tmp/ws2".to_string()),
        ..Config::default()
    };
    let app = App::new(config, vec![ws1, ws2], false);
    assert_eq!(app.screen, Screen::Dashboard);
    assert_eq!(
        app.active_workspace.unwrap().root_path,
        std::path::PathBuf::from("/tmp/ws2")
    );
}

#[test]
fn test_new_multiple_with_invalid_default_shows_selector() {
    let ws1 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws1"));
    let ws2 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws2"));
    let config = Config {
        default_workspace: Some("/tmp/nonexistent".to_string()),
        ..Config::default()
    };
    let app = App::new(config, vec![ws1, ws2], false);
    assert_eq!(app.screen, Screen::Workspaces);
    assert!(app.active_workspace.is_none());
}

fn app_with_discovered_data() -> App {
    let ws1 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws1"));
    let ws2 = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws2"));
    let mut app = App::new(Config::default(), vec![ws1, ws2], false);
    app.select_workspace(0);
    let repo = OwnedRepo::new("acme", git_same_core::types::Repo::test("rocket", "acme"));
    app.orgs = vec!["acme".to_string()];
    app.repos_by_org
        .insert("acme".to_string(), vec![repo.clone()]);
    app.all_repos = vec![repo];
    app.last_status_scan = Some(std::time::Instant::now());
    app
}

#[test]
fn reopening_the_active_workspace_keeps_its_discovered_data() {
    let mut app = app_with_discovered_data();

    app.select_workspace(0);

    assert_eq!(app.all_repos.len(), 1);
    assert_eq!(app.orgs, vec!["acme".to_string()]);
    assert_eq!(app.repos_by_org.len(), 1);
    assert!(
        app.last_status_scan.is_none(),
        "the dashboard still asks for a fresh status scan"
    );
}

#[test]
fn switching_workspaces_drops_the_discovered_data() {
    let mut app = app_with_discovered_data();

    app.select_workspace(1);

    assert_eq!(
        app.active_workspace.as_ref().map(|ws| ws.root_path.clone()),
        Some(std::path::PathBuf::from("/tmp/ws2"))
    );
    assert!(app.all_repos.is_empty());
    assert!(app.orgs.is_empty());
    assert!(app.repos_by_org.is_empty());
    assert!(app.last_status_scan.is_none());
}
