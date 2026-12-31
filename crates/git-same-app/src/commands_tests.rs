use super::*;
use std::sync::{Mutex, MutexGuard};

static CONFIG_ENV_LOCK: Mutex<()> = Mutex::new(());

struct ConfigEnvGuard {
    _lock: MutexGuard<'static, ()>,
    previous: Option<String>,
}

impl ConfigEnvGuard {
    fn new(path: &std::path::Path) -> Self {
        let lock = CONFIG_ENV_LOCK.lock().unwrap();
        let previous = std::env::var("GIT_SAME_CONFIG_DIR").ok();
        std::env::set_var("GIT_SAME_CONFIG_DIR", path);
        // Fail fast if isolation ever breaks: writing through the real user
        // config would leave temp workspaces registered on the developer's Mac.
        let resolved = Config::default_path().expect("default_path");
        assert!(
            resolved.starts_with(path),
            "test config path {} escaped {}",
            resolved.display(),
            path.display()
        );
        Self {
            _lock: lock,
            previous,
        }
    }
}

impl Drop for ConfigEnvGuard {
    fn drop(&mut self) {
        match &self.previous {
            Some(previous) => std::env::set_var("GIT_SAME_CONFIG_DIR", previous),
            None => std::env::remove_var("GIT_SAME_CONFIG_DIR"),
        }
    }
}

struct TestDir {
    path: std::path::PathBuf,
}

impl TestDir {
    fn new(name: &str) -> Self {
        let unique = format!(
            "git-same-app-{}-{}-{}",
            name,
            std::process::id(),
            jiff::Timestamp::now().as_nanosecond()
        );
        let path = std::env::temp_dir().join(unique);
        std::fs::create_dir_all(&path).unwrap();
        Self { path }
    }

    fn path(&self) -> &std::path::Path {
        &self.path
    }
}

impl Drop for TestDir {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.path);
    }
}

fn default_provider_input() -> WorkspaceProviderDto {
    WorkspaceProviderDto {
        kind: "github".to_string(),
        label: "GitHub".to_string(),
        api_url: None,
        prefer_ssh: true,
    }
}

fn default_filter_input() -> FilterOptionsDto {
    FilterOptionsDto {
        include_archived: false,
        include_forks: false,
        orgs: Vec::new(),
        exclude_repos: Vec::new(),
    }
}

fn default_clone_input() -> CloneOptionsDto {
    CloneOptionsDto {
        depth: 0,
        branch: String::new(),
        recurse_submodules: false,
    }
}

fn workspace_input(root: &std::path::Path) -> WorkspaceInput {
    WorkspaceInput {
        id: None,
        root: root.display().to_string(),
        provider: default_provider_input(),
        username: "manuel".to_string(),
        orgs: vec!["acme".to_string()],
        include_repos: vec!["acme/widgets".to_string()],
        exclude_repos: vec!["acme/legacy".to_string()],
        structure: Some("{org}/{repo}".to_string()),
        sync_mode: Some("fetch".to_string()),
        clone_options: Some(default_clone_input()),
        filters: default_filter_input(),
        concurrency: Some(2),
        refresh_interval: Some(20),
        default: true,
    }
}

fn agent_in(state: MonitorAgentState) -> MonitorLaunchAgentStatusDto {
    MonitorLaunchAgentStatusDto {
        state,
        message: format!("{state:?}"),
        ..MonitorAgentStatus::unsupported()
    }
}

#[test]
fn monitor_requirement_treats_a_long_first_scan_as_healthy() {
    assert!(monitor_is_healthy(&agent_in(MonitorAgentState::Starting)));
    assert!(monitor_is_healthy(&agent_in(MonitorAgentState::Running)));
    assert_eq!(
        monitor_requirement_suggestion(Some(&agent_in(MonitorAgentState::Starting)), None, "3.2.0"),
        None
    );
}

#[test]
fn monitor_requirement_does_not_call_an_intentional_stop_broken() {
    let stopped = agent_in(MonitorAgentState::Disabled);
    assert!(!monitor_is_healthy(&stopped));
    assert_eq!(
        monitor_requirement_suggestion(Some(&stopped), None, "3.2.0"),
        Some("Start monitoring to see Finder badges".to_string())
    );
}

#[test]
fn monitor_requirement_prefers_the_concrete_error_detail() {
    let failed = agent_in(MonitorAgentState::Failed).failed("launchctl bootstrap failed");
    assert_eq!(
        monitor_requirement_message(Some(&failed), None, "3.2.0"),
        "launchctl bootstrap failed"
    );
}

#[test]
fn read_status_snapshot_returns_none_when_status_file_is_missing() {
    let temp = TestDir::new("missing-status");
    let ipc = IpcConfig {
        dir: temp.path().join("ipc"),
    };

    let snapshot = read_status_snapshot_with(&ipc).unwrap();

    assert!(snapshot.stale);
    assert!(snapshot.updated_at.is_none());
    assert!(
        snapshot.status.is_none(),
        "missing status file must not trigger a fallback scan"
    );
}

#[test]
fn read_status_snapshot_freshness_does_not_depend_on_the_monitor_process() {
    let temp = TestDir::new("stale-monitor");
    let ipc = IpcConfig {
        dir: temp.path().join("ipc"),
    };
    ipc.ensure_dir().unwrap();

    let mut stale_status = FinderStatus::new(u32::MAX, git_same_core::timestamp::now_rfc3339());
    stale_status.repos = Vec::new();
    StatusFileWriter::new(ipc.status_file_path())
        .write(&stale_status)
        .unwrap();

    let snapshot = read_status_snapshot_with(&ipc).unwrap();

    // The recorded PID is dead, but the data was written just now: process
    // health is the monitor status's business, not the snapshot's.
    assert!(!snapshot.stale);
    assert!(snapshot.updated_at.is_some());
    let status = snapshot
        .status
        .expect("the last-known status must surface from disk");
    assert!(status.repos.is_empty());
}

#[cfg(unix)]
#[test]
fn read_status_snapshot_removes_a_status_symlink_and_reports_absent() {
    use std::os::unix::fs::symlink;

    let temp = TestDir::new("status-symlink");
    let ipc = IpcConfig {
        dir: temp.path().join("ipc"),
    };
    ipc.ensure_dir().unwrap();

    // Simulate the pre-upgrade layout: status.json is a symlink into another
    // location (the app-group container). Following it would re-trigger the
    // cross-app TCC prompt.
    let external_target = temp.path().join("container-status.json");
    let mut external = FinderStatus::new(4242, git_same_core::timestamp::now_rfc3339());
    external.repos = Vec::new();
    StatusFileWriter::new(external_target.clone())
        .write(&external)
        .unwrap();
    let status_path = ipc.status_file_path();
    symlink(&external_target, &status_path).unwrap();
    assert!(std::fs::symlink_metadata(&status_path)
        .unwrap()
        .file_type()
        .is_symlink());

    let snapshot = read_status_snapshot_with(&ipc).unwrap();

    // The guard unlinks the symlink and reports status absent rather than
    // dereferencing it into the container.
    assert!(snapshot.status.is_none());
    assert!(snapshot.stale);
    assert!(
        std::fs::symlink_metadata(&status_path).is_err(),
        "status.json symlink must be removed"
    );
}

#[test]
fn read_status_snapshot_reports_stale_when_status_file_is_corrupt() {
    let temp = TestDir::new("status-corrupt");
    let ipc = IpcConfig {
        dir: temp.path().join("ipc"),
    };
    ipc.ensure_dir().unwrap();
    std::fs::write(ipc.status_file_path(), "{ not json").unwrap();

    let snapshot = read_status_snapshot_with(&ipc).unwrap();

    // A corrupt file must degrade to "no status, stale", not an error.
    assert!(snapshot.status.is_none());
    assert!(snapshot.stale);
    assert!(snapshot.updated_at.is_some());
}

#[test]
fn ensure_config_creates_default_config() {
    let temp = TestDir::new("ensure-config");
    let _env = ConfigEnvGuard::new(temp.path());

    let config = ensure_config_inner().unwrap();

    assert!(config.exists);
    assert!(std::path::Path::new(&config.config_path).exists());
    assert_eq!(config.sync_mode, "fetch");
    assert_eq!(config.structure, "{org}/{repo}");
}

#[test]
fn save_app_config_round_trips_structured_fields() {
    let temp = TestDir::new("save-config");
    let _env = ConfigEnvGuard::new(temp.path());
    ensure_config_inner().unwrap();

    let saved = save_app_config_inner(AppConfigInput {
        structure: "{provider}/{org}/{repo}".to_string(),
        concurrency: 3,
        sync_mode: "pull".to_string(),
        default_workspace: Some("~/repos".to_string()),
        refresh_interval: 60,
        clone: CloneOptionsDto {
            depth: 1,
            branch: "main".to_string(),
            recurse_submodules: true,
        },
        filters: FilterOptionsDto {
            include_archived: true,
            include_forks: true,
            orgs: vec!["acme".to_string(), " ".to_string()],
            exclude_repos: vec!["acme/skip".to_string()],
        },
        workspaces: vec!["~/repos".to_string()],
        finder: FinderConfigDto {
            scan_roots: vec!["~/Code".to_string()],
            max_depth: 5,
            exclude_dirs: vec!["node_modules".to_string(), "target".to_string()],
            show_ambient: false,
        },
        monitor: MonitorConfigInput {
            fullscan_interval_secs: 90,
        },
    })
    .unwrap();
    let loaded = read_app_config().unwrap();

    assert_eq!(saved, loaded);
    assert_eq!(loaded.structure, "{provider}/{org}/{repo}");
    assert_eq!(loaded.sync_mode, "pull");
    assert_eq!(loaded.clone.depth, 1);
    assert_eq!(loaded.filters.orgs, vec!["acme"]);
    assert!(!loaded.finder.show_ambient);
    assert_eq!(loaded.monitor.fullscan_interval_secs, 90);
}

#[test]
fn workspace_save_and_delete_only_remove_metadata() {
    let temp = TestDir::new("workspace-crud");
    let _env = ConfigEnvGuard::new(temp.path());
    ensure_config_inner().unwrap();
    let root = temp.path().join("workspace");
    let repo_file = root.join("acme/widgets/keep.txt");
    std::fs::create_dir_all(repo_file.parent().unwrap()).unwrap();
    std::fs::write(&repo_file, "keep").unwrap();

    let detail = save_workspace_inner(workspace_input(&root)).unwrap();

    assert_eq!(detail.name, "workspace");
    assert!(detail.default);
    assert!(root.join(".git-same/config.toml").exists());
    assert_eq!(
        read_workspace(detail.id.clone()).unwrap().orgs,
        vec!["acme"]
    );

    let workspaces = delete_workspace_inner(detail.id).unwrap();

    assert!(workspaces.is_empty());
    assert!(!root.join(".git-same").exists());
    assert!(repo_file.exists());
    let config = Config::load().unwrap();
    assert!(config.default_workspace.is_none());
    assert!(config.workspaces.is_empty());
}

#[test]
fn set_default_workspace_can_set_and_clear_default() {
    let temp = TestDir::new("workspace-default");
    let _env = ConfigEnvGuard::new(temp.path());
    ensure_config_inner().unwrap();
    let root = temp.path().join("workspace");
    let detail = save_workspace_inner(WorkspaceInput {
        default: false,
        ..workspace_input(&root)
    })
    .unwrap();

    let listed = set_default_workspace_inner(Some(detail.id.clone())).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(listed[0].default);

    let listed = set_default_workspace_inner(None).unwrap();
    assert_eq!(listed.len(), 1);
    assert!(!listed[0].default);
}

#[test]
fn save_workspace_can_clear_existing_default() {
    let temp = TestDir::new("workspace-clear-default");
    let _env = ConfigEnvGuard::new(temp.path());
    ensure_config_inner().unwrap();
    let root = temp.path().join("workspace");
    let detail = save_workspace_inner(workspace_input(&root)).unwrap();

    let updated = save_workspace_inner(WorkspaceInput {
        id: Some(detail.id),
        default: false,
        ..workspace_input(&root)
    })
    .unwrap();

    assert!(!updated.default);
    assert!(Config::load().unwrap().default_workspace.is_none());
}

#[test]
fn save_workspace_drops_the_discovery_cache_even_when_orgs_are_unchanged() {
    let temp = TestDir::new("workspace-cache");
    let _env = ConfigEnvGuard::new(temp.path());
    ensure_config_inner().unwrap();
    let root = temp.path().join("workspace");
    let detail = save_workspace_inner(workspace_input(&root)).unwrap();
    let cache = root.join(".git-same/cache.json");
    std::fs::write(&cache, "{}").unwrap();

    // Same orgs: a filter or the provider may still have changed, and the
    // cache holds what was found under the old ones.
    save_workspace_inner(WorkspaceInput {
        id: Some(detail.id),
        ..workspace_input(&root)
    })
    .unwrap();

    assert!(!cache.exists());
}

#[tokio::test]
async fn read_workspace_structure_uses_discovery_cache() {
    let temp = TestDir::new("workspace-structure");
    let _env = ConfigEnvGuard::new(temp.path());
    ensure_config_inner().unwrap();
    let root = temp.path().join("workspace");
    let detail = save_workspace_inner(WorkspaceInput {
        structure: Some("{provider}/{org}/{repo}".to_string()),
        ..workspace_input(&root)
    })
    .unwrap();
    let local_repo = root.join("github/acme/widgets");
    std::fs::create_dir_all(&local_repo).unwrap();

    let repo = git_same_core::types::Repo {
        id: 42,
        name: "widgets".to_string(),
        full_name: "acme/widgets".to_string(),
        ssh_url: "git@github.com:acme/widgets.git".to_string(),
        clone_url: "https://github.com/acme/widgets.git".to_string(),
        default_branch: "main".to_string(),
        private: false,
        archived: false,
        fork: false,
        pushed_at: None,
        description: None,
    };
    let saved = WorkspaceManager::load(&root).unwrap();
    let config = Config::load().unwrap();
    let orchestrator = workspace_orchestrator(&saved, &config, String::new());
    let cache = DiscoveryCache::new(
        "manuel".to_string(),
        orchestrator.cache_inputs(&saved.provider),
        HashMap::from([("github".to_string(), vec![OwnedRepo::new("acme", repo)])]),
    );
    CacheManager::for_workspace(&root)
        .unwrap()
        .save(&cache)
        .unwrap();

    // A cache discovered under other filters answers a different question:
    // with forks included it would have to hold forks, which this one lacks.
    let mut widened = saved.clone();
    widened.filters.include_forks = true;
    let widened_orchestrator = workspace_orchestrator(&widened, &config, String::new());
    assert!(load_structure_cache(&widened, &widened_orchestrator)
        .unwrap()
        .is_none());

    let structure = read_workspace_structure_inner(detail.id).await.unwrap();

    assert_eq!(structure.source, "cache");
    assert_eq!(structure.host, "github.com");
    assert_eq!(structure.repos.len(), 1);
    assert_eq!(structure.repos[0].full_name, "acme/widgets");
    assert_eq!(structure.repos[0].url, "https://github.com/acme/widgets");
    assert_eq!(
        std::fs::canonicalize(&structure.repos[0].local_path).unwrap(),
        std::fs::canonicalize(&local_repo).unwrap()
    );
    assert!(structure.repos[0].local_exists);
}

#[test]
fn requirement_check_dto_maps_core_result() {
    let dto = requirement_check_dto(CheckResult {
        name: "Git".to_string(),
        passed: true,
        message: "git version 2.0".to_string(),
        suggestion: None,
        critical: true,
    });

    assert_eq!(dto.name, "Git");
    assert!(dto.passed);
    assert_eq!(dto.message, "git version 2.0");
    assert!(dto.critical);
}

#[test]
fn parse_pluginkit_output_marks_enabled_extension() {
    let stdout = "+    com.zaai.git-same.badges(3.1.0)    \
                  /Applications/Git-Same.app/Contents/PlugIns/GitSameBadges.appex\n";
    let result = parse_pluginkit_output(stdout, FINDER_EXTENSION_ID);
    assert_eq!(
        result,
        ExtensionStatus {
            installed: true,
            enabled: true,
        }
    );
}

#[test]
fn parse_pluginkit_output_marks_disabled_extension() {
    let stdout = "-    com.zaai.git-same.badges(3.1.0)    \
                  /Applications/Git-Same.app/Contents/PlugIns/GitSameBadges.appex\n";
    let result = parse_pluginkit_output(stdout, FINDER_EXTENSION_ID);
    assert_eq!(
        result,
        ExtensionStatus {
            installed: true,
            enabled: false,
        }
    );
}

#[test]
fn parse_pluginkit_output_returns_uninstalled_for_empty_stdout() {
    let result = parse_pluginkit_output("", FINDER_EXTENSION_ID);
    assert_eq!(
        result,
        ExtensionStatus {
            installed: false,
            enabled: false,
        }
    );
}

#[test]
fn parse_pluginkit_output_ignores_other_extensions() {
    let stdout = "+    com.apple.dt.Xcode.SimulatorTrampoline(15.0)    \
                  /Applications/Xcode.app/Contents/PlugIns/SimulatorTrampoline.appex\n\
                  -    com.example.other(1.0)    /Applications/Other.app\n";
    let result = parse_pluginkit_output(stdout, FINDER_EXTENSION_ID);
    assert_eq!(
        result,
        ExtensionStatus {
            installed: false,
            enabled: false,
        }
    );
}

/// Spec 7.2: a settings form loaded before `gisa monitor --stop` must not
/// re-enable monitoring when it is saved afterwards. The same write path
/// used to reset `[ui] custom_folder_icon`.
#[test]
fn stale_settings_form_after_cli_stop_keeps_monitoring_stopped() {
    let temp = TestDir::new("stale-form");
    let _env = ConfigEnvGuard::new(temp.path());
    let form = ensure_config_inner().unwrap();
    assert!(form.monitor.autostart);
    let path = std::path::PathBuf::from(&form.config_path);

    // The CLI stops monitoring and the user opts out of folder icons.
    git_same_core::config::edit::set_monitor_autostart(&path, false).unwrap();
    let text = std::fs::read_to_string(&path).unwrap();
    assert!(text.contains("custom_folder_icon = true"));
    std::fs::write(
        &path,
        text.replace("custom_folder_icon = true", "custom_folder_icon = false"),
    )
    .unwrap();

    let saved = save_app_config_inner(AppConfigInput {
        structure: form.structure,
        concurrency: 5,
        sync_mode: form.sync_mode,
        default_workspace: form.default_workspace,
        refresh_interval: form.refresh_interval,
        clone: form.clone,
        filters: form.filters,
        workspaces: form.workspaces,
        finder: form.finder,
        monitor: MonitorConfigInput {
            fullscan_interval_secs: form.monitor.fullscan_interval_secs,
        },
    })
    .unwrap();

    assert_eq!(saved.concurrency, 5);
    assert!(!saved.monitor.autostart, "the CLI stop must survive");
    let config = Config::load_from(&path).unwrap();
    assert!(!config.ui.custom_folder_icon, "[ui] must survive");
}

#[test]
fn saving_settings_never_replaces_a_malformed_config() {
    let temp = TestDir::new("malformed-save");
    let _env = ConfigEnvGuard::new(temp.path());
    let form = ensure_config_inner().unwrap();
    let broken = "concurrency = = 1\n";
    std::fs::write(&form.config_path, broken).unwrap();

    let result = save_app_config_inner(AppConfigInput {
        structure: form.structure,
        concurrency: 5,
        sync_mode: form.sync_mode,
        default_workspace: None,
        refresh_interval: form.refresh_interval,
        clone: form.clone,
        filters: form.filters,
        workspaces: form.workspaces,
        finder: form.finder,
        monitor: MonitorConfigInput {
            fullscan_interval_secs: 30,
        },
    });

    assert!(result.is_err());
    assert_eq!(std::fs::read_to_string(&form.config_path).unwrap(), broken);
}

#[test]
fn open_url_accepts_the_urls_the_ui_actually_sends() {
    for url in [
        "x-apple.systempreferences:com.apple.LoginItems-Settings.extension",
        "x-apple.systempreferences:com.apple.preference.security?Privacy_AllFiles",
        "https://github.com/zaai-com/git-same",
    ] {
        assert!(is_openable(url), "{url}");
    }
}

#[test]
fn open_url_refuses_anything_else() {
    for url in [
        // `open` would read this as a flag.
        "-a/Applications/Calculator.app",
        // Launches a local file rather than a settings pane.
        "file:///Applications/Calculator.app",
        "/Applications/Calculator.app",
        "http://example.com",
        // Scheme present but nothing to open.
        "https://",
        "x-apple.systempreferences:",
        "",
        // Whitespace would let a crafted string carry a second argument.
        "https://example.com /Applications/Calculator.app",
    ] {
        assert!(!is_openable(url), "{url}");
    }
}

#[test]
fn open_url_scheme_match_is_case_insensitive() {
    assert!(is_openable("HTTPS://example.com"));
    assert!(is_openable(
        "X-Apple.SystemPreferences:com.apple.LoginItems-Settings.extension"
    ));
}

fn running_agent() -> MonitorLaunchAgentStatusDto {
    agent_in(MonitorAgentState::Running)
}

fn snapshot_with_monitor_version(version: Option<&str>) -> StatusSnapshot {
    let mut status = FinderStatus::new(4242, "2026-07-07T00:00:00Z".to_string());
    status.monitor_version = version.map(str::to_string);
    StatusSnapshot {
        status_path: "/tmp/status.json".to_string(),
        updated_at: Some("2026-07-07T00:00:00Z".to_string()),
        stale: false,
        status: Some(status),
    }
}

#[test]
fn monitor_requirement_flags_version_skew() {
    let agent = running_agent();
    let snapshot = snapshot_with_monitor_version(Some("3.1.0"));

    assert_eq!(
        monitor_requirement_message(Some(&agent), Some(&snapshot), "3.2.0"),
        "Monitor is running a different build (3.1.0) than the app (3.2.0)"
    );
    assert_eq!(
        monitor_requirement_suggestion(Some(&agent), Some(&snapshot), "3.2.0"),
        Some("Restart the monitor so it runs the same build as the app".to_string())
    );
}

#[test]
fn monitor_requirement_ignores_matching_version() {
    let agent = running_agent();
    let snapshot = snapshot_with_monitor_version(Some("3.2.0"));

    // Matching versions leave the healthy agent message and no skew hint.
    assert_eq!(
        monitor_requirement_message(Some(&agent), Some(&snapshot), "3.2.0"),
        "Running"
    );
    assert_eq!(
        monitor_requirement_suggestion(Some(&agent), Some(&snapshot), "3.2.0"),
        None
    );
}

#[test]
fn monitor_requirement_fails_pass_on_version_skew() {
    let agent = running_agent();

    // A running monitor on a mismatched build must not pass, so the row's
    // state agrees with its "different build" message and restart suggestion.
    let skewed = snapshot_with_monitor_version(Some("3.1.0"));
    assert!(!monitor_requirement_passed(
        Some(&agent),
        Some(&skewed),
        "3.2.0"
    ));

    // Matching builds still pass.
    let matched = snapshot_with_monitor_version(Some("3.2.0"));
    assert!(monitor_requirement_passed(
        Some(&agent),
        Some(&matched),
        "3.2.0"
    ));
}

#[test]
fn extension_election_maps_to_pluginkit_verbs() {
    assert_eq!(ExtensionElection::Use.pluginkit_arg(), "use");
    assert_eq!(ExtensionElection::Ignore.pluginkit_arg(), "ignore");
}

fn snapshot_with_fda(monitor: Option<bool>, stale: bool) -> StatusSnapshot {
    let mut status = FinderStatus::new(4242, "2026-07-07T00:00:00Z".to_string());
    status.full_disk_access = monitor;
    StatusSnapshot {
        status_path: "/tmp/status.json".to_string(),
        updated_at: Some("2026-07-07T00:00:00Z".to_string()),
        stale,
        status: Some(status),
    }
}

#[test]
fn fda_gate_prefers_a_fresh_monitor_answer() {
    // The monitor holds the grant even though this process does not (for
    // example a dev build): badges can render, so the gate passes. The monitor's
    // own answer wins regardless of which agent installed it.
    assert!(fda_gate_passes(
        FullDiskAccess::Denied,
        Some(true),
        true,
        false
    ));
    assert!(fda_gate_passes(
        FullDiskAccess::Denied,
        Some(true),
        true,
        true
    ));
    // The monitor lacks the grant even though this process has it (grant
    // landed after the monitor started): badges would stay blank.
    assert!(!fda_gate_passes(
        FullDiskAccess::Granted,
        Some(false),
        true,
        true
    ));
}

#[test]
fn fda_gate_falls_back_to_the_host_probe_without_a_fresh_monitor() {
    assert!(fda_gate_passes(
        FullDiskAccess::Granted,
        Some(false),
        false,
        false
    ));
    assert!(!fda_gate_passes(FullDiskAccess::Denied, None, false, true));
    // Unknown never passes: the gate must not enable badges on a guess.
    assert!(!fda_gate_passes(FullDiskAccess::Unknown, None, true, true));
    assert!(!fda_gate_passes(
        FullDiskAccess::NotApplicable,
        None,
        false,
        true
    ));
}

#[test]
fn fda_gate_withholds_the_host_probe_from_a_foreign_identity_monitor() {
    // A fresh monitor reporting no answer is a pre-3.2 build. The host probe
    // only transfers to it when the agent runs this app's executable; a
    // CLI-owned (or unknown) agent runs a helper under its own TCC identity, so
    // enabling badges would leave them silently blank.
    assert!(!fda_gate_passes(FullDiskAccess::Granted, None, true, false));
    assert!(fda_gate_passes(FullDiskAccess::Granted, None, true, true));

    // A stale or absent monitor keeps the plain fallback, so a first-run setup
    // with nothing installed yet is never blocked by this.
    assert!(fda_gate_passes(FullDiskAccess::Granted, None, false, false));
}

#[test]
fn full_disk_access_dto_reports_both_identities() {
    let stale_snapshot = snapshot_with_fda(Some(false), true);

    let dto = full_disk_access_dto(FullDiskAccess::Granted, Some(&stale_snapshot), true);

    assert_eq!(dto.host, "granted");
    assert_eq!(dto.monitor, Some(false));
    assert!(!dto.monitor_fresh);
    // Stale monitor: the host probe decides.
    assert!(dto.granted);

    let fresh_snapshot = snapshot_with_fda(Some(false), false);
    let dto = full_disk_access_dto(FullDiskAccess::Granted, Some(&fresh_snapshot), true);
    assert!(dto.monitor_fresh);
    // Fresh monitor without the grant: its answer wins.
    assert!(!dto.granted);

    let dto = full_disk_access_dto(FullDiskAccess::Denied, None, true);
    assert_eq!(dto.host, "denied");
    assert_eq!(dto.monitor, None);
    assert!(!dto.monitor_fresh);
    assert!(!dto.granted);
}

#[test]
fn full_disk_access_message_explains_each_state() {
    let granted = full_disk_access_dto(FullDiskAccess::Granted, None, true);
    assert_eq!(full_disk_access_message(&granted), "granted to Git-Same");

    let stale_monitor = full_disk_access_dto(
        FullDiskAccess::Granted,
        Some(&snapshot_with_fda(Some(false), true)),
        true,
    );
    assert!(
        stale_monitor.granted,
        "stale monitor must not block the host grant"
    );

    let fresh_lagging_monitor = full_disk_access_dto(
        FullDiskAccess::Granted,
        Some(&snapshot_with_fda(Some(false), false)),
        true,
    );
    assert!(full_disk_access_message(&fresh_lagging_monitor).contains("restart the monitor"));

    let denied = full_disk_access_dto(FullDiskAccess::Denied, None, true);
    assert_eq!(
        full_disk_access_message(&denied),
        "not granted (required for Finder badges)"
    );

    let unknown = full_disk_access_dto(FullDiskAccess::Unknown, None, true);
    assert_eq!(
        full_disk_access_message(&unknown),
        "could not be determined"
    );

    let not_applicable = full_disk_access_dto(FullDiskAccess::NotApplicable, None, true);
    assert_eq!(
        full_disk_access_message(&not_applicable),
        "not applicable on this platform"
    );
}

/// The config lock is held elsewhere: the command waits on a worker, so the
/// thread that called it (the UI thread in the app) keeps running.
#[tokio::test]
async fn a_config_write_waits_for_the_lock_without_blocking_its_caller() {
    let temp = TestDir::new("config-write-async");
    let _env = ConfigEnvGuard::new(temp.path());
    let config_path = Config::default_path().unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(git_same_core::config::config_lock_path(&config_path))
        .unwrap();
    held.lock().unwrap();

    let write = ensure_config();
    tokio::pin!(write);
    // A blocking command would not return control before the 20 s lock limit.
    let started = std::time::Instant::now();
    assert!(tokio::time::timeout(Duration::from_millis(200), &mut write)
        .await
        .is_err());
    assert!(started.elapsed() < Duration::from_secs(5));
    assert!(!config_path.exists());

    drop(held);
    assert!(write.await.unwrap().exists);
    assert!(config_path.exists());
}
