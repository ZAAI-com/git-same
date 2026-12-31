use super::*;

#[test]
fn scan_empty_directory_finds_nothing() {
    let temp = tempfile::tempdir().unwrap();
    let found = scan_for_workspaces(temp.path(), 3);
    assert!(found.is_empty());
}

#[test]
fn scan_finds_git_same_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let ws_root = temp.path().join("my-workspace");
    let dot_dir = ws_root.join(".git-same");
    std::fs::create_dir_all(&dot_dir).unwrap();
    std::fs::write(
        dot_dir.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();

    let found = scan_for_workspaces(temp.path(), 3);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0], std::fs::canonicalize(&ws_root).unwrap());
}

#[test]
fn scan_does_not_recurse_into_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let outer = temp.path().join("outer");
    let outer_dot = outer.join(".git-same");
    std::fs::create_dir_all(&outer_dot).unwrap();
    std::fs::write(
        outer_dot.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();

    // Inner workspace — should NOT appear because we stop recursing at outer
    let inner = outer.join("inner");
    let inner_dot = inner.join(".git-same");
    std::fs::create_dir_all(&inner_dot).unwrap();
    std::fs::write(
        inner_dot.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();

    let found = scan_for_workspaces(temp.path(), 5);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0], std::fs::canonicalize(&outer).unwrap());
}

#[cfg(unix)]
#[test]
fn scan_ignores_symlinked_directories() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let ws_root = temp.path().join("my-workspace");
    let dot_dir = ws_root.join(".git-same");
    std::fs::create_dir_all(&dot_dir).unwrap();
    std::fs::write(
        dot_dir.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();

    symlink(&ws_root, temp.path().join("workspace-link")).unwrap();

    let found = scan_for_workspaces(temp.path(), 3);
    assert_eq!(found.len(), 1);
    assert_eq!(found[0], std::fs::canonicalize(&ws_root).unwrap());
}

#[test]
fn run_register_with_custom_config_path_updates_registry() {
    let temp = tempfile::tempdir().unwrap();
    // The registration takes the config lock of the default config dir.
    let _config = crate::test_support::RedirectedConfig::blocking_to(&temp.path().join("default"));
    let scan_root = temp.path().join("scan-root");
    let ws_root = scan_root.join("team").join("project");
    let dot_dir = ws_root.join(".git-same");
    std::fs::create_dir_all(&dot_dir).unwrap();
    std::fs::write(
        dot_dir.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();

    let custom_config_path = temp.path().join("custom-config.toml");
    std::fs::write(
        &custom_config_path,
        git_same_core::config::Config::default_toml(),
    )
    .unwrap();

    let args = crate::cli::ScanArgs {
        path: Some(scan_root),
        depth: 5,
        register: true,
    };
    let output = git_same_core::output::Output::quiet();
    run(&args, Some(&custom_config_path), &output).unwrap();

    let cfg = git_same_core::config::Config::load_from(&custom_config_path).unwrap();
    assert_eq!(cfg.workspaces.len(), 1);
    let expected_suffix = std::path::Path::new("scan-root")
        .join("team")
        .join("project");
    assert!(
        std::path::Path::new(&cfg.workspaces[0]).ends_with(&expected_suffix),
        "Unexpected registered workspace path: {}",
        cfg.workspaces[0]
    );
    assert!(temp.path().join("default").join("config.lock").exists());
}

#[test]
fn register_with_custom_config_keeps_an_edit_saved_while_it_waited() {
    use git_same_core::config::{config_lock_path, WorkspaceStore};

    let temp = tempfile::tempdir().unwrap();
    let default_dir = temp.path().join("default");
    let _config = crate::test_support::RedirectedConfig::blocking_to(&default_dir);
    let scan_root = temp.path().join("scan-root");
    let ws_root = scan_root.join("team").join("project");
    let dot_dir = ws_root.join(".git-same");
    std::fs::create_dir_all(&dot_dir).unwrap();
    std::fs::write(
        dot_dir.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();
    let custom_config_path = temp.path().join("custom-config.toml");
    std::fs::write(
        &custom_config_path,
        git_same_core::config::Config::default_toml(),
    )
    .unwrap();

    // Another writer holds the config lock while the scan runs.
    std::fs::create_dir_all(&default_dir).unwrap();
    let held = std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(config_lock_path(&default_dir.join("config.toml")))
        .unwrap();
    held.lock().unwrap();
    let registry = custom_config_path.clone();
    let scanner = std::thread::spawn(move || {
        let args = crate::cli::ScanArgs {
            path: Some(scan_root),
            depth: 5,
            register: true,
        };
        run(
            &args,
            Some(&registry),
            &git_same_core::output::Output::quiet(),
        )
    });
    std::thread::sleep(std::time::Duration::from_millis(200));
    // That writer saves an edit, then lets go.
    WorkspaceStore::update(&ws_root, |ws| ws.orgs = vec!["acme".to_string()]).unwrap();
    drop(held);

    assert_eq!(scanner.join().unwrap().unwrap(), 1);
    assert_eq!(WorkspaceStore::load(&ws_root).unwrap().orgs, vec!["acme"]);
    let cfg = git_same_core::config::Config::load_from(&custom_config_path).unwrap();
    assert_eq!(cfg.workspaces.len(), 1);
}

#[test]
fn run_returns_error_when_custom_config_is_invalid() {
    let temp = tempfile::tempdir().unwrap();
    let scan_root = temp.path().join("scan-root");
    let ws_root = scan_root.join("team").join("project");
    let dot_dir = ws_root.join(".git-same");
    std::fs::create_dir_all(&dot_dir).unwrap();
    std::fs::write(
        dot_dir.join("config.toml"),
        "[provider]\nkind = \"github\"\n",
    )
    .unwrap();

    let invalid_config_path = temp.path().join("invalid-config.toml");
    std::fs::write(&invalid_config_path, "invalid = [").unwrap();

    let args = crate::cli::ScanArgs {
        path: Some(scan_root),
        depth: 5,
        register: false,
    };
    let output = git_same_core::output::Output::quiet();
    let err = run(&args, Some(&invalid_config_path), &output).unwrap_err();
    assert!(err.to_string().contains("Failed to parse config"));
}

/// Three workspaces under `scan`, in the order the scan visits them.
fn three_workspaces(scan: &Path) -> crate::cli::ScanArgs {
    for name in ["a", "b", "c"] {
        let dot_dir = scan.join(name).join(".git-same");
        std::fs::create_dir_all(&dot_dir).unwrap();
        std::fs::write(
            dot_dir.join("config.toml"),
            "[provider]\nkind = \"github\"\n",
        )
        .unwrap();
    }
    crate::cli::ScanArgs {
        path: Some(scan.to_path_buf()),
        depth: 2,
        register: true,
    }
}

/// Registers into `registry` (`None`: the default config) while the second
/// attempt finds the config lock held, then retries.
fn stops_at_the_first_busy_lock_and_resumes(default_dir: &Path, registry: Option<&Path>) {
    let temp = tempfile::tempdir().unwrap();
    let args = three_workspaces(temp.path());
    let _config = crate::test_support::RedirectedConfig::blocking_to(default_dir);
    let registry_path = registry
        .map(Path::to_path_buf)
        .unwrap_or_else(|| default_dir.join("config.toml"));
    Config::write_default_to(&registry_path).unwrap();
    let output = Output::quiet();

    let attempts = std::cell::Cell::new(0);
    let error = run_with(&args, registry, &output, &|ws_root| {
        attempts.set(attempts.get() + 1);
        if attempts.get() == 2 {
            return Err(AppError::ConfigBusy);
        }
        register(ws_root, registry)
    })
    .unwrap_err();

    assert!(matches!(error, AppError::ConfigBusy));
    assert_eq!(error.exit_code(), 9);
    assert_eq!(attempts.get(), 2, "nothing is tried after the timeout");
    let saved = Config::load_from(&registry_path).unwrap().workspaces;
    assert_eq!(saved.len(), 1);

    let retried = std::cell::Cell::new(0);
    let registered = run_with(&args, registry, &output, &|ws_root| {
        retried.set(retried.get() + 1);
        register(ws_root, registry)
    })
    .unwrap();
    assert_eq!((registered, retried.get()), (2, 2), "the saved one is kept");
    let saved = Config::load_from(&registry_path).unwrap().workspaces;
    assert_eq!(saved.len(), 3);
}

#[test]
fn register_stops_at_the_first_busy_lock_with_the_default_registry() {
    let temp = tempfile::tempdir().unwrap();
    stops_at_the_first_busy_lock_and_resumes(temp.path(), None);
}

#[test]
fn register_stops_at_the_first_busy_lock_with_a_custom_registry() {
    let temp = tempfile::tempdir().unwrap();
    let registry = temp.path().join("custom.toml");
    stops_at_the_first_busy_lock_and_resumes(&temp.path().join("default"), Some(&registry));
}

#[test]
fn an_ordinary_failure_does_not_stop_the_other_registrations() {
    let temp = tempfile::tempdir().unwrap();
    let args = three_workspaces(&temp.path().join("scan"));
    let registry = temp.path().join("custom.toml");
    Config::write_default_to(&registry).unwrap();
    let attempts = std::cell::Cell::new(0);

    let error = run_with(&args, Some(&registry), &Output::quiet(), &|_| {
        attempts.set(attempts.get() + 1);
        Err(AppError::config("unreadable"))
    })
    .unwrap_err();

    assert_eq!(attempts.get(), 3);
    assert!(error.to_string().contains("3 workspace(s)"), "{error}");
}
