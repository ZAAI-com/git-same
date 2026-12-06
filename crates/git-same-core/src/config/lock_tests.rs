use super::*;
use crate::config::{WorkspaceConfig, WorkspaceStore};
use crate::test_support::RedirectedConfigDir;
use std::sync::mpsc;
use std::time::Instant;

/// Holds `path` on a handle of its own, as another process would.
fn hold(path: &Path) -> File {
    let file = OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap();
    file.lock().unwrap();
    file
}

#[test]
fn the_write_runs_and_its_value_comes_back() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    assert_eq!(with_config_lock(|| Ok(41 + 1)).unwrap(), 42);
}

#[test]
fn an_error_of_the_write_is_passed_through() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    let result: Result<(), AppError> = with_config_lock(|| Err(AppError::config("no such key")));
    let message = result.unwrap_err().to_string();
    assert!(message.contains("no such key"), "{message}");
}

#[test]
fn the_lock_file_sits_next_to_the_redirected_config() {
    let temp = tempfile::tempdir().unwrap();
    let dir = temp.path().join("not-yet-created");
    let _config = RedirectedConfigDir::to(&dir);

    with_config_lock(|| Ok(())).unwrap();

    assert_eq!(
        config_lock_path(&dir.join("config.toml")),
        dir.join("config.lock")
    );
    assert!(dir.join("config.lock").is_file());
    assert!(
        !dir.join("config.toml").exists(),
        "only the lock is created"
    );
}

#[test]
fn a_held_lock_makes_the_write_wait_then_run() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    let lock_path = temp.path().join("config.lock");
    let (held_tx, held_rx) = mpsc::channel();
    let holder = std::thread::spawn(move || {
        let file = hold(&lock_path);
        held_tx.send(()).unwrap();
        std::thread::sleep(Duration::from_millis(300));
        drop(file);
    });
    held_rx.recv().unwrap();

    let started = Instant::now();
    with_config_lock(|| Ok(())).unwrap();

    assert!(
        started.elapsed() >= Duration::from_millis(200),
        "the write ran while another handle held the lock"
    );
    holder.join().unwrap();
}

#[test]
fn a_lock_held_for_the_whole_wait_is_busy_and_the_write_never_runs() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    let _held = hold(&temp.path().join("config.lock"));

    let mut ran = false;
    let result = with_config_lock_waiting(Duration::from_millis(300), || {
        ran = true;
        Ok(())
    });

    assert!(matches!(result, Err(AppError::ConfigBusy)), "{result:?}");
    assert!(!ran);
}

#[test]
fn two_writers_never_drop_each_others_change() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    let global = temp.path().join("config.toml");
    std::fs::write(&global, Config::default_toml()).unwrap();
    let root = temp.path().join("ws");
    std::fs::create_dir_all(&root).unwrap();
    WorkspaceStore::save_with_registry_config_path(&WorkspaceConfig::new_from_root(&root), &global)
        .unwrap();

    // The first writer has read the file and is about to write it back
    // when the second one starts its own cycle.
    let (reading_tx, reading_rx) = mpsc::channel();
    let first_root = root.clone();
    let first = std::thread::spawn(move || {
        with_config_lock(|| {
            WorkspaceStore::update(&first_root, |ws| {
                reading_tx.send(()).unwrap();
                std::thread::sleep(Duration::from_millis(200));
                ws.orgs.push("acme".to_string());
            })
        })
        .unwrap();
    });
    reading_rx.recv().unwrap();
    with_config_lock(|| WorkspaceStore::update(&root, |ws| ws.username = "octocat".to_string()))
        .unwrap();
    first.join().unwrap();

    let saved = WorkspaceStore::load(&root).unwrap();
    assert_eq!(saved.orgs, vec!["acme"]);
    assert_eq!(saved.username, "octocat");
}

#[test]
fn a_busy_control_lock_is_reported_as_a_busy_config() {
    let busy: Result<Result<(), AppError>, MonitorAgentError> = Err(MonitorAgentError::Busy);
    assert!(matches!(flatten(busy), Err(AppError::ConfigBusy)));

    let other: Result<Result<(), AppError>, MonitorAgentError> =
        Err(MonitorAgentError::Unsupported);
    assert!(matches!(flatten(other), Err(AppError::MonitorAgent(_))));
}

#[cfg(debug_assertions)]
#[test]
#[should_panic(expected = "not re-entrant")]
fn a_nested_call_fails_at_once() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    let _ = with_config_lock(|| with_config_lock(|| Ok(())));
}

#[test]
fn the_guard_is_released_after_a_failed_write() {
    let temp = tempfile::tempdir().unwrap();
    let _config = RedirectedConfigDir::to(temp.path());
    let _ = with_config_lock(|| -> Result<(), AppError> { Err(AppError::config("failed")) });
    with_config_lock(|| Ok(())).unwrap();
}
