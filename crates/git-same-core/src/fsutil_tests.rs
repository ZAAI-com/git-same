use super::*;

#[test]
fn atomic_write_creates_parents_and_replaces_content() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("nested").join("file.json");
    atomic_write(&path, b"one", None).unwrap();
    atomic_write(&path, b"two", None).unwrap();
    assert_eq!(std::fs::read_to_string(&path).unwrap(), "two");
}

#[test]
fn atomic_write_accepts_a_bare_relative_filename() {
    // The working directory is process state: share the crate-wide lock that
    // every other test changing or reading it holds.
    let _lock = crate::test_support::lock_env();
    let dir = tempfile::tempdir().unwrap();
    let previous = std::env::current_dir().unwrap();
    std::env::set_current_dir(dir.path()).unwrap();
    let result = atomic_write(Path::new("file.json"), b"one", None);
    std::env::set_current_dir(previous).unwrap();
    result.unwrap();
    assert_eq!(std::fs::read(dir.path().join("file.json")).unwrap(), b"one");
}

#[test]
fn atomic_write_leaves_no_temp_files() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("file.toml");
    atomic_write(&path, b"x = 1", None).unwrap();
    let names: Vec<_> = std::fs::read_dir(dir.path())
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, vec!["file.toml".to_string()]);
}

#[test]
fn temp_sibling_names_are_unique_and_keep_the_directory() {
    let path = std::path::Path::new("/tmp/example/config.toml");
    let a = temp_sibling(path);
    let b = temp_sibling(path);
    assert_ne!(a, b);
    assert_eq!(a.parent(), path.parent());
    assert!(a.to_string_lossy().ends_with(TEMP_SUFFIX));
}

#[cfg(unix)]
#[test]
fn atomic_write_applies_mode() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("agent.plist");
    atomic_write(&path, b"x", Some(0o644)).unwrap();
    let mode = std::fs::metadata(&path).unwrap().permissions().mode() & 0o777;
    assert_eq!(mode, 0o644);
}

#[cfg(unix)]
#[test]
fn atomic_write_preserves_existing_mode_when_unspecified() {
    use std::os::unix::fs::PermissionsExt;
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("config.toml");
    std::fs::write(&path, "old").unwrap();
    std::fs::set_permissions(&path, std::fs::Permissions::from_mode(0o600)).unwrap();
    atomic_write(&path, b"new", None).unwrap();
    assert_eq!(
        std::fs::metadata(path).unwrap().permissions().mode() & 0o777,
        0o600
    );
}

#[cfg(unix)]
#[test]
fn atomic_write_preserves_relative_symlink() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.toml");
    let link = dir.path().join("config.toml");
    std::fs::write(&target, "old").unwrap();
    symlink("real.toml", &link).unwrap();
    atomic_write(&link, b"new", None).unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "new");
}

#[cfg(unix)]
#[test]
fn atomic_write_preserves_absolute_symlink() {
    use std::os::unix::fs::symlink;
    let dir = tempfile::tempdir().unwrap();
    let target = dir.path().join("real.toml");
    let link = dir.path().join("config.toml");
    std::fs::write(&target, "old").unwrap();
    symlink(&target, &link).unwrap();
    atomic_write(&link, b"new", None).unwrap();
    assert!(std::fs::symlink_metadata(&link)
        .unwrap()
        .file_type()
        .is_symlink());
    assert_eq!(std::fs::read_to_string(target).unwrap(), "new");
}

#[test]
fn sync_dir_ignores_missing_directories() {
    sync_dir(Some(std::path::Path::new(
        "/nonexistent-directory-for-tests",
    )));
    sync_dir(None);
}

fn open_lock(path: &Path) -> std::fs::File {
    std::fs::OpenOptions::new()
        .read(true)
        .write(true)
        .create(true)
        .truncate(false)
        .open(path)
        .unwrap()
}

#[test]
fn lock_within_takes_a_free_lock_without_sleeping() {
    let dir = tempfile::tempdir().unwrap();
    let file = open_lock(&dir.path().join("x.lock"));
    let slept = std::cell::Cell::new(0);
    let held = lock_within(
        &file,
        std::time::Duration::from_secs(1),
        std::time::Duration::from_millis(100),
        &|_| slept.set(slept.get() + 1),
    )
    .unwrap();
    assert!(held);
    assert_eq!(slept.get(), 0);
}

#[test]
fn lock_within_gives_up_after_the_limit_when_another_handle_holds_it() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.lock");
    let holder = open_lock(&path);
    holder.lock().unwrap();
    let contender = open_lock(&path);

    let slept = std::cell::Cell::new(0);
    let held = lock_within(
        &contender,
        std::time::Duration::from_millis(300),
        std::time::Duration::from_millis(100),
        &|_| slept.set(slept.get() + 1),
    )
    .unwrap();
    assert!(!held);
    assert_eq!(
        slept.get(),
        3,
        "one try per poll until the limit, then busy"
    );

    let no_wait = lock_within(
        &contender,
        std::time::Duration::ZERO,
        std::time::Duration::from_millis(100),
        &|_| panic!("a zero limit never sleeps"),
    )
    .unwrap();
    assert!(!no_wait);

    // A child forked by another test thread may keep the closed handle for
    // a moment, so the free lock gets a short real wait.
    drop(holder);
    assert!(lock_within(
        &contender,
        std::time::Duration::from_secs(2),
        std::time::Duration::from_millis(10),
        &std::thread::sleep,
    )
    .unwrap());
}

#[test]
fn lock_within_cuts_the_last_wait_to_what_is_left_of_the_limit() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.lock");
    let holder = open_lock(&path);
    holder.lock().unwrap();
    let contender = open_lock(&path);

    let naps = std::cell::RefCell::new(Vec::new());
    let held = lock_within(
        &contender,
        std::time::Duration::from_millis(250),
        std::time::Duration::from_millis(100),
        &|nap| naps.borrow_mut().push(nap.as_millis()),
    )
    .unwrap();

    assert!(!held);
    assert_eq!(naps.into_inner(), vec![100, 100, 50]);
}

#[test]
fn lock_within_refuses_a_zero_poll_unless_it_tries_only_once() {
    let dir = tempfile::tempdir().unwrap();
    let path = dir.path().join("x.lock");
    let holder = open_lock(&path);
    holder.lock().unwrap();
    let contender = open_lock(&path);
    let zero = std::time::Duration::ZERO;

    let error = lock_within(&contender, std::time::Duration::from_secs(1), zero, &|_| {
        panic!("a refused wait never sleeps")
    })
    .unwrap_err();
    assert_eq!(error.kind(), std::io::ErrorKind::InvalidInput);

    let once = lock_within(&contender, zero, zero, &|_| panic!("one try never sleeps")).unwrap();
    assert!(!once);
}
