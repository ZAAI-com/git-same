use super::*;

#[test]
fn test_new_state() {
    let state = SetupState::new("~/Git-Same/GitHub");
    assert_eq!(state.step, SetupStep::Requirements);
    assert!(!state.should_quit);
    assert_eq!(state.base_path, "~/Git-Same/GitHub");
    assert_eq!(state.provider_choices.len(), 6);
    assert!(state.provider_choices[0].available);
    assert!(!state.provider_choices[2].available); // GitLab
    assert!(!state.path_suggestions_mode);
    assert!(!state.path_browse_mode);
    assert!(state.path_browse_entries.is_empty());
    assert!(!state.path_browse_show_hidden);
    assert!(state.path_browse_error.is_none());
    assert!(state.path_browse_info.is_none());
    assert!(state.path_suggestions.is_empty());
    assert_eq!(state.tick_count, 0);
    assert!(!state.is_first_setup);
    assert!(!state.checks_triggered);
    assert!(!state.checks_loading);
    assert!(!state.config_was_created);
}

#[test]
fn test_first_setup_starts_with_requirements() {
    let state = SetupState::with_first_setup("~/Git-Same/GitHub", true);
    assert_eq!(state.step, SetupStep::Requirements);
    assert!(state.is_first_setup);
}

#[test]
fn test_non_first_setup_starts_with_requirements() {
    let state = SetupState::with_first_setup("~/Git-Same/GitHub", false);
    assert_eq!(state.step, SetupStep::Requirements);
    assert!(!state.is_first_setup);
}

#[test]
fn test_populate_path_suggestions() {
    let mut state = SetupState::new("~/test-path");
    state.populate_path_suggestions();
    assert_eq!(state.path_suggestions.len(), 1);
    assert_eq!(state.path_suggestions[0].path, "~/test-path");
    assert_eq!(state.path_suggestions[0].label, "terminal folder");
    assert!(!state.path_suggestions_mode);
}

#[test]
fn test_tilde_collapse() {
    if let Ok(home) = std::env::var("HOME") {
        let path = format!("{}/projects", home);
        assert_eq!(super::tilde_collapse(&path), "~/projects");
    }
    assert_eq!(super::tilde_collapse("/tmp/foo"), "/tmp/foo");
}

#[test]
fn test_step_navigation() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    assert_eq!(state.step, SetupStep::Requirements);

    state.next_step();
    assert_eq!(state.step, SetupStep::SelectProvider);

    state.next_step();
    assert_eq!(state.step, SetupStep::Authenticate);

    state.prev_step();
    assert_eq!(state.step, SetupStep::SelectProvider);
}

#[test]
fn test_requirements_to_provider() {
    let mut state = SetupState::with_first_setup("~/Git-Same/GitHub", true);
    assert_eq!(state.step, SetupStep::Requirements);

    state.next_step();
    assert_eq!(state.step, SetupStep::SelectProvider);
    assert!(!state.should_quit);
}

#[test]
fn test_provider_back_to_requirements() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.step = SetupStep::SelectProvider;
    state.prev_step();
    assert_eq!(state.step, SetupStep::Requirements);
    assert!(!state.should_quit);
}

#[test]
fn test_confirm_goes_to_complete() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.step = SetupStep::Confirm;
    state.next_step();
    assert_eq!(state.step, SetupStep::Complete);
    assert!(!state.should_quit);
}

#[test]
fn test_complete_next_quits() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.step = SetupStep::Complete;
    state.next_step();
    assert!(state.should_quit);
    assert!(matches!(state.outcome, Some(SetupOutcome::Completed)));
}

#[test]
fn test_selected_orgs() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.orgs = vec![
        OrgEntry {
            name: "org1".to_string(),
            repo_count: 5,
            selected: true,
        },
        OrgEntry {
            name: "org2".to_string(),
            repo_count: 3,
            selected: false,
        },
        OrgEntry {
            name: "org3".to_string(),
            repo_count: 8,
            selected: true,
        },
    ];
    let selected = state.selected_orgs();
    assert_eq!(selected, vec!["org1", "org3"]);
}

#[test]
fn test_cancel_from_requirements() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.prev_step();
    assert!(state.should_quit);
    assert!(matches!(state.outcome, Some(SetupOutcome::Cancelled)));
}

#[test]
fn test_requirements_passed_all_critical_pass() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.check_results = vec![
        crate::checks::CheckResult {
            name: "Git".to_string(),
            passed: true,
            message: "ok".to_string(),
            suggestion: None,
            critical: true,
        },
        crate::checks::CheckResult {
            name: "SSH".to_string(),
            passed: false,
            message: "not found".to_string(),
            suggestion: None,
            critical: false, // warning only
        },
    ];
    assert!(state.requirements_passed());
}

#[test]
fn test_requirements_passed_critical_fail() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.check_results = vec![crate::checks::CheckResult {
        name: "Git".to_string(),
        passed: false,
        message: "not found".to_string(),
        suggestion: None,
        critical: true,
    }];
    assert!(!state.requirements_passed());
}

#[test]
fn test_requirements_passed_empty_is_false() {
    let state = SetupState::new("~/Git-Same/GitHub");
    assert!(!state.requirements_passed());
}

#[test]
fn test_step_number() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    assert_eq!(state.step_number(), 1); // Requirements
    state.step = SetupStep::SelectProvider;
    assert_eq!(state.step_number(), 2);
    state.step = SetupStep::Authenticate;
    assert_eq!(state.step_number(), 3);
    state.step = SetupStep::SelectOrgs;
    assert_eq!(state.step_number(), 4);
    state.step = SetupStep::SelectPath;
    assert_eq!(state.step_number(), 5);
    state.step = SetupStep::Confirm;
    assert_eq!(state.step_number(), 6);
    state.step = SetupStep::Complete;
    assert_eq!(state.step_number(), 6);
}

#[test]
fn test_total_steps_is_six() {
    assert_eq!(SetupState::TOTAL_STEPS, 6);
}

fn org(name: &str, repo_count: usize) -> OrgEntry {
    OrgEntry {
        name: name.to_string(),
        repo_count,
        selected: true,
    }
}

fn edit_state(orgs: &[&str]) -> SetupState {
    let mut ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws"));
    ws.orgs = orgs.iter().map(|o| o.to_string()).collect();
    SetupState::for_org_edit(ws, "token".to_string(), Some("me".to_string()))
}

#[test]
fn for_org_edit_starts_on_org_step_with_discovery_pending() {
    let state = edit_state(&["a"]);
    assert!(state.is_org_edit());
    assert_eq!(state.step, SetupStep::SelectOrgs);
    assert_eq!(state.auth_status, AuthStatus::Success);
    assert_eq!(state.auth_token.as_deref(), Some("token"));
    assert!(state.org_loading);
    assert!(!state.org_discovery_in_progress);
}

#[test]
fn apply_discovered_orgs_preselects_configured_orgs_and_keeps_missing_ones() {
    let mut state = edit_state(&["b", "gone"]);
    state.org_loading = true;
    state.apply_discovered_orgs(vec![org("c", 1), org("b", 2), org("a", 3)]);

    let summary: Vec<(&str, bool)> = state
        .orgs
        .iter()
        .map(|o| (o.name.as_str(), o.selected))
        .collect();
    assert_eq!(
        summary,
        vec![("a", false), ("b", true), ("c", false), ("gone", true)]
    );
    assert!(!state.org_loading);
    assert_eq!(state.selected_orgs(), vec!["b", "gone"]);
}

#[test]
fn apply_discovered_orgs_with_empty_config_selects_all() {
    let mut state = edit_state(&[]);
    state.apply_discovered_orgs(vec![org("a", 1), org("b", 2)]);
    assert!(state.orgs.iter().all(|o| o.selected));
}

#[test]
fn prev_step_on_org_edit_cancels() {
    let mut state = edit_state(&["a"]);
    state.prev_step();
    assert!(state.should_quit);
    assert!(matches!(state.outcome, Some(SetupOutcome::Cancelled)));
    assert_eq!(state.step, SetupStep::SelectOrgs);
}

#[test]
fn build_workspace_provider_uses_the_edited_workspace_provider() {
    let mut ws = WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws"));
    ws.provider.kind = ProviderKind::GitHubEnterprise;
    ws.provider.api_url = Some("https://ghe.example.com/api/v3".to_string());
    ws.provider.prefer_ssh = false;
    let state = SetupState::for_org_edit(ws, "token".to_string(), None);

    let provider = state.build_workspace_provider();
    assert_eq!(provider.kind, ProviderKind::GitHubEnterprise);
    assert_eq!(
        provider.api_url.as_deref(),
        Some("https://ghe.example.com/api/v3")
    );
    assert!(!provider.prefer_ssh);
}

#[test]
fn build_workspace_provider_without_edit_uses_wizard_choice() {
    let state = SetupState::new("~/Git-Same/GitHub");
    let provider = state.build_workspace_provider();
    assert_eq!(provider.kind, state.selected_provider());
    assert!(provider.api_url.is_none());
}

fn org_save() -> SetupSave {
    SetupSave::Orgs {
        selected: Box::new(WorkspaceConfig::new_from_root(std::path::Path::new(
            "/tmp/ws",
        ))),
    }
}

#[test]
fn request_save_clears_the_error_and_numbers_each_request() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.error_message = Some("Another git-same process is busy".to_string());

    state.request_save(org_save());

    assert!(state.is_saving() && state.has_pending_save());
    assert!(state.error_message.is_none());
    let first = state.save_request;
    let mut other = SetupState::new("~/Git-Same/GitHub");
    other.request_save(org_save());
    assert!(first > 0 && other.save_request != first);
}

#[test]
fn a_pending_save_is_taken_once_and_stays_saving() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.request_save(org_save());
    let request = state.save_request;

    let (taken, _) = state.take_pending_save().expect("the requested save");
    assert_eq!(taken, request);
    assert!(state.take_pending_save().is_none());
    assert!(!state.has_pending_save());
    assert!(state.is_saving(), "saving until the answer is applied");
}

#[test]
fn leaving_after_a_save_completes_and_before_it_cancels() {
    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.leave();
    assert!(matches!(state.outcome, Some(SetupOutcome::Cancelled)));
    assert!(state.should_quit);

    let mut state = SetupState::new("~/Git-Same/GitHub");
    state.saved = true;
    state.leave();
    assert!(matches!(state.outcome, Some(SetupOutcome::Completed)));

    let mut state = SetupState::for_org_edit(
        WorkspaceConfig::new_from_root(std::path::Path::new("/tmp/ws")),
        "token".to_string(),
        None,
    );
    state.saved = true;
    state.prev_step();
    assert!(matches!(state.outcome, Some(SetupOutcome::Completed)));
}
