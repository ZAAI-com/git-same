use super::*;
use crate::test_support::lock_env;
use std::path::Path;

fn with_temp_home<T>(home: &Path, f: impl FnOnce() -> T) -> T {
    // Crate-wide, so the env readers in `ipc::mod_tests` are held off too.
    let _lock = lock_env();
    let original_home = std::env::var("HOME").ok();
    let original_userprofile = std::env::var("USERPROFILE").ok();
    let original_xdg_config_home = std::env::var("XDG_CONFIG_HOME").ok();
    let original_git_same_config_dir = std::env::var("GIT_SAME_CONFIG_DIR").ok();
    #[cfg(windows)]
    let original_appdata = std::env::var("APPDATA").ok();

    struct HomeRestore {
        home: Option<String>,
        userprofile: Option<String>,
        xdg_config_home: Option<String>,
        git_same_config_dir: Option<String>,
        #[cfg(windows)]
        appdata: Option<String>,
    }

    impl Drop for HomeRestore {
        fn drop(&mut self) {
            if let Some(value) = self.home.take() {
                std::env::set_var("HOME", value);
            } else {
                std::env::remove_var("HOME");
            }

            if let Some(value) = self.userprofile.take() {
                std::env::set_var("USERPROFILE", value);
            } else {
                std::env::remove_var("USERPROFILE");
            }

            if let Some(value) = self.xdg_config_home.take() {
                std::env::set_var("XDG_CONFIG_HOME", value);
            } else {
                std::env::remove_var("XDG_CONFIG_HOME");
            }

            if let Some(value) = self.git_same_config_dir.take() {
                std::env::set_var("GIT_SAME_CONFIG_DIR", value);
            } else {
                std::env::remove_var("GIT_SAME_CONFIG_DIR");
            }

            #[cfg(windows)]
            if let Some(value) = self.appdata.take() {
                std::env::set_var("APPDATA", value);
            } else {
                std::env::remove_var("APPDATA");
            }
        }
    }

    let config_dir = home.join(".config").join("git-same");
    std::env::set_var("GIT_SAME_CONFIG_DIR", &config_dir);

    let _restore = HomeRestore {
        home: original_home,
        userprofile: original_userprofile,
        xdg_config_home: original_xdg_config_home,
        git_same_config_dir: original_git_same_config_dir,
        #[cfg(windows)]
        appdata: original_appdata,
    };
    std::env::set_var("HOME", home);
    std::env::set_var("USERPROFILE", home);
    std::env::set_var("XDG_CONFIG_HOME", home.join(".config"));
    #[cfg(windows)]
    {
        let appdata = home.join("AppData").join("Roaming");
        std::fs::create_dir_all(&appdata).ok();
        std::env::set_var("APPDATA", &appdata);
    }
    // Fail fast if isolation ever breaks: a test that resolves the real
    // user config would silently register temp workspaces in
    // ~/.config/git-same/config.toml instead of failing.
    let resolved = crate::config::Config::default_path().expect("default_path");
    assert!(
        resolved.starts_with(home),
        "test config path {} escaped the temp home {}",
        resolved.display(),
        home.display()
    );
    f()
}

#[test]
fn dot_dir_cache_and_config_paths_are_derived_from_root() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("my-workspace");
    std::fs::create_dir_all(&root).unwrap();

    let dot_dir = WorkspaceStore::dot_dir(&root);
    let config = WorkspaceStore::config_path(&root);
    let cache = WorkspaceStore::cache_path(&root);
    let history = WorkspaceStore::sync_history_path(&root);

    assert_eq!(dot_dir, root.join(".git-same"));
    assert_eq!(config, root.join(".git-same/config.toml"));
    assert_eq!(cache, root.join(".git-same/cache.json"));
    assert_eq!(history, root.join(".git-same/sync-history.json"));
}

#[test]
fn load_returns_error_when_no_config_exists() {
    let temp = tempfile::tempdir().unwrap();
    let err = WorkspaceStore::load(temp.path()).unwrap_err();
    assert!(err.to_string().contains("No workspace config found"));
}

#[test]
fn save_creates_dot_dir_and_config_file() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();
    let root = temp.path().join("my-ws");
    std::fs::create_dir_all(&root).unwrap();

    with_temp_home(&home, || {
        let config_path = crate::config::Config::default_path().unwrap();
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        std::fs::write(&config_path, crate::config::Config::default_toml()).unwrap();

        let ws = WorkspaceConfig::new_from_root(&root);
        WorkspaceStore::save(&ws).unwrap();

        assert!(WorkspaceStore::config_path(&root).exists());
    });
}

#[test]
fn load_from_path_roundtrip_sets_root_path_from_parent() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("roundtrip");
    let dot_dir = root.join(".git-same");
    std::fs::create_dir_all(&dot_dir).unwrap();

    let ws = WorkspaceConfig::new_from_root(&root);
    let config_path = dot_dir.join("config.toml");
    std::fs::write(&config_path, ws.to_toml().unwrap()).unwrap();

    let loaded = WorkspaceStore::load_from_path(&config_path).unwrap();
    // root_path is canonicalized, so compare the file name component
    assert_eq!(loaded.root_path.file_name(), root.file_name());
}

#[test]
fn delete_returns_error_when_dot_dir_missing() {
    let temp = tempfile::tempdir().unwrap();
    // No .git-same/ directory inside temp, so delete should fail
    let err = WorkspaceStore::delete(temp.path()).unwrap_err();
    assert!(err.to_string().contains("No workspace config found"));
}

#[test]
fn delete_keeps_workspace_files_when_registry_update_fails() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    with_temp_home(&home, || {
        let global_config_path = crate::config::Config::default_path().unwrap();
        std::fs::create_dir_all(global_config_path.parent().unwrap()).unwrap();
        std::fs::write(&global_config_path, "invalid = [").unwrap();

        let root = temp.path().join("my-ws");
        let dot_dir = WorkspaceStore::dot_dir(&root);
        std::fs::create_dir_all(&dot_dir).unwrap();
        std::fs::write(
            dot_dir.join("config.toml"),
            "[provider]\nkind = \"github\"\n",
        )
        .unwrap();

        let err = WorkspaceStore::delete(&root).unwrap_err();
        assert!(err
            .to_string()
            .contains("is malformed and was left untouched"));
        assert!(
            dot_dir.exists(),
            ".git-same should remain when unregister fails"
        );
    });
}

#[test]
fn delete_with_relative_root_removes_registered_workspace() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    with_temp_home(&home, || {
        let global_config_path = crate::config::Config::default_path().unwrap();
        std::fs::create_dir_all(global_config_path.parent().unwrap()).unwrap();
        std::fs::write(&global_config_path, crate::config::Config::default_toml()).unwrap();

        let root = temp.path().join("my-ws");
        let dot_dir = WorkspaceStore::dot_dir(&root);
        std::fs::create_dir_all(&dot_dir).unwrap();
        std::fs::write(
            dot_dir.join("config.toml"),
            "[provider]\nkind = \"github\"\n",
        )
        .unwrap();

        let canonical_root = std::fs::canonicalize(&root).unwrap();
        let registry_path = crate::config::workspace::tilde_collapse_path(&canonical_root);
        crate::config::Config::add_to_registry_at(&global_config_path, &registry_path).unwrap();

        let original_cwd = std::env::current_dir().unwrap();
        std::env::set_current_dir(temp.path()).unwrap();
        struct CwdRestore(std::path::PathBuf);
        impl Drop for CwdRestore {
            fn drop(&mut self) {
                let _ = std::env::set_current_dir(&self.0);
            }
        }
        let _cwd_restore = CwdRestore(original_cwd);

        WorkspaceStore::delete(std::path::Path::new("my-ws")).unwrap();

        assert!(!dot_dir.exists(), ".git-same should be deleted");
        let cfg = crate::config::Config::load_from(&global_config_path).unwrap();
        assert!(
            cfg.workspaces.is_empty(),
            "workspace registry should be empty after delete"
        );
    });
}

#[test]
fn save_returns_error_when_global_config_is_missing() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    with_temp_home(&home, || {
        let root = temp.path().join("my-ws");
        std::fs::create_dir_all(&root).unwrap();

        let ws = WorkspaceConfig::new_from_root(&root);
        let err = WorkspaceStore::save(&ws).unwrap_err();
        assert!(err.to_string().contains("Run 'gisa init' first"));
        assert!(!WorkspaceStore::config_path(&root).exists());
        assert!(!WorkspaceStore::dot_dir(&root).exists());
    });
}

#[test]
fn save_updates_registry_when_global_config_exists() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    with_temp_home(&home, || {
        let config_path = crate::config::Config::default_path().unwrap();
        std::fs::create_dir_all(config_path.parent().unwrap()).unwrap();
        std::fs::write(&config_path, crate::config::Config::default_toml()).unwrap();

        let root = temp.path().join("my-ws");
        std::fs::create_dir_all(&root).unwrap();

        let ws = WorkspaceConfig::new_from_root(&root);
        WorkspaceStore::save(&ws).unwrap();

        let cfg = crate::config::Config::load_from(&config_path).unwrap();
        assert_eq!(cfg.workspaces.len(), 1);
    });
}

#[test]
fn save_with_registry_config_path_uses_explicit_config_file() {
    let temp = tempfile::tempdir().unwrap();
    let root = temp.path().join("my-ws");
    std::fs::create_dir_all(&root).unwrap();

    let custom_config_path = temp.path().join("custom-config.toml");
    std::fs::write(&custom_config_path, crate::config::Config::default_toml()).unwrap();

    let ws = WorkspaceConfig::new_from_root(&root);
    WorkspaceStore::save_with_registry_config_path(&ws, &custom_config_path).unwrap();

    assert!(WorkspaceStore::config_path(&root).exists());

    let cfg = crate::config::Config::load_from(&custom_config_path).unwrap();
    assert_eq!(cfg.workspaces.len(), 1);
    assert_eq!(
        cfg.workspaces[0],
        crate::config::workspace::tilde_collapse_path(&root)
    );
}

#[test]
fn save_rolls_back_new_workspace_write_when_registry_update_fails() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    with_temp_home(&home, || {
        let global_config_path = crate::config::Config::default_path().unwrap();
        std::fs::create_dir_all(global_config_path.parent().unwrap()).unwrap();
        std::fs::write(&global_config_path, "invalid = [").unwrap();

        let root = temp.path().join("my-ws");
        std::fs::create_dir_all(&root).unwrap();

        let ws = WorkspaceConfig::new_from_root(&root);
        let err = WorkspaceStore::save(&ws).unwrap_err();
        assert!(err
            .to_string()
            .contains("is malformed and was left untouched"));
        assert!(!WorkspaceStore::config_path(&root).exists());
        assert!(!WorkspaceStore::dot_dir(&root).exists());
    });
}

#[test]
fn save_restores_existing_workspace_config_when_registry_update_fails() {
    let temp = tempfile::tempdir().unwrap();
    let home = temp.path().join("home");
    std::fs::create_dir_all(&home).unwrap();

    with_temp_home(&home, || {
        let global_config_path = crate::config::Config::default_path().unwrap();
        std::fs::create_dir_all(global_config_path.parent().unwrap()).unwrap();
        std::fs::write(&global_config_path, "invalid = [").unwrap();

        let root = temp.path().join("my-ws");
        let dot_dir = WorkspaceStore::dot_dir(&root);
        std::fs::create_dir_all(&dot_dir).unwrap();

        let mut previous = WorkspaceConfig::new_from_root(&root);
        previous.username = "before".to_string();
        let previous_content = previous.to_toml().unwrap();
        let config_path = WorkspaceStore::config_path(&root);
        std::fs::write(&config_path, &previous_content).unwrap();

        let mut ws = WorkspaceConfig::new_from_root(&root);
        ws.username = "after".to_string();
        let err = WorkspaceStore::save(&ws).unwrap_err();
        assert!(err
            .to_string()
            .contains("is malformed and was left untouched"));

        let restored = std::fs::read_to_string(&config_path).unwrap();
        assert_eq!(restored, previous_content);
        assert!(dot_dir.exists());
    });
}

/// A workspace with these orgs, saved through its own global config file in
/// `dir`, so no test environment is needed.
fn saved_workspace(dir: &Path, orgs: &[&str]) -> WorkspaceConfig {
    let global = dir.join("config.toml");
    std::fs::write(&global, crate::config::Config::default_toml()).unwrap();
    let root = dir.join("ws");
    std::fs::create_dir_all(&root).unwrap();
    let mut ws = WorkspaceConfig::new_from_root(&root);
    ws.orgs = orgs.iter().map(|org| org.to_string()).collect();
    WorkspaceStore::save_with_registry_config_path(&ws, &global).unwrap();
    ws
}

#[test]
fn update_changes_the_workspace_as_it_is_on_disk_now() {
    // Saving collapses the root against HOME, which `with_temp_home` swaps.
    let _lock = lock_env();
    let temp = tempfile::tempdir().unwrap();
    let stale = saved_workspace(temp.path(), &["acme"]);
    let root = stale.root_path.clone();

    // Another process adds an org after `stale` was loaded.
    WorkspaceStore::update(&root, |ws| ws.orgs.push("acme-labs".to_string())).unwrap();

    // The holder of the stale copy records its sync.
    let stamp = "2026-12-06T10:03:00+00:00";
    let saved =
        WorkspaceStore::update(&root, |ws| ws.last_synced = Some(stamp.to_string())).unwrap();

    assert_eq!(saved.orgs, vec!["acme", "acme-labs"]);
    let on_disk = WorkspaceStore::load(&root).unwrap();
    assert_eq!(
        on_disk.orgs,
        vec!["acme", "acme-labs"],
        "the other edit must survive"
    );
    assert_eq!(on_disk.last_synced.as_deref(), Some(stamp));
}

#[test]
fn update_needs_an_existing_workspace_but_no_global_config() {
    // Saving collapses the root against HOME, which `with_temp_home` swaps.
    let _lock = lock_env();
    let temp = tempfile::tempdir().unwrap();
    let missing = temp.path().join("nowhere");
    assert!(WorkspaceStore::update(&missing, |_| {}).is_err());
    assert!(!missing.exists(), "a failed update creates nothing");

    let ws = saved_workspace(temp.path(), &["acme"]);
    std::fs::remove_file(temp.path().join("config.toml")).unwrap();
    WorkspaceStore::update(&ws.root_path, |ws| ws.orgs.clear()).unwrap();
    assert!(WorkspaceStore::load(&ws.root_path).unwrap().orgs.is_empty());
}

#[test]
fn a_config_write_leaves_only_the_config_file_behind() {
    // Saving collapses the root against HOME, which `with_temp_home` swaps.
    let _lock = lock_env();
    let temp = tempfile::tempdir().unwrap();
    let ws = saved_workspace(temp.path(), &["acme"]);
    WorkspaceStore::update(&ws.root_path, |ws| ws.orgs.clear()).unwrap();

    let names: Vec<String> = std::fs::read_dir(WorkspaceStore::dot_dir(&ws.root_path))
        .unwrap()
        .map(|entry| entry.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(
        names,
        vec![CONFIG_FILE],
        "no temp file of the replace is left"
    );
}
