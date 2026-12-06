use super::*;
use crate::types::finder_status::{
    Badge, FinderBranchInfo, FinderRepoStatus, FinderStatus, FinderWorkspaceInfo,
};
use std::path::PathBuf;

fn sample_status() -> FinderStatus {
    let mut status = FinderStatus::new(12345, "2026-04-04T10:30:00Z".to_string());
    status.workspaces.push(FinderWorkspaceInfo {
        name: "github".to_string(),
        root: PathBuf::from("/Users/test/repos"),
        orgs: vec!["zaai-com".to_string()],
    });
    status.repos.push(FinderRepoStatus {
        path: PathBuf::from("/Users/test/repos/zaai-com/git-same"),
        workspace: Some("github".to_string()),
        org: Some("zaai-com".to_string()),
        badge: Badge::Green,
        current_branch: "main".to_string(),
        default_branch: Some("main".to_string()),
        commit_count: 847,
        staged_count: 0,
        unstaged_count: 0,
        untracked_count: 0,
        ahead: 0,
        behind: 0,
        stash_count: 0,
        has_important_ignored_files: false,
        important_ignored_files: Vec::new(),
        branches: vec![FinderBranchInfo {
            name: "main".to_string(),
            upstream: Some("origin/main".to_string()),
            ahead: 0,
            behind: 0,
            synced: true,
        }],
        all_branches_synced: true,
        remotes: vec![],
        worktrees: Vec::new(),
        all_worktrees_synced: true,
        read_error: None,
    });
    status
}

#[test]
fn test_write_and_read_roundtrip() {
    let temp = tempfile::tempdir().unwrap();
    let writer = StatusFileWriter::new(temp.path().join("status.json"));

    let status = sample_status();
    writer.write(&status).unwrap();

    assert!(writer.exists());

    let read_back = writer.read().unwrap();
    assert_eq!(read_back, status);
}

#[test]
fn test_write_creates_parent_dirs() {
    let temp = tempfile::tempdir().unwrap();
    let writer = StatusFileWriter::new(temp.path().join("sub/dir/status.json"));

    let status = FinderStatus::new(1, "now".to_string());
    writer.write(&status).unwrap();

    assert!(writer.exists());
}

#[test]
fn test_write_overwrites_existing() {
    let temp = tempfile::tempdir().unwrap();
    let writer = StatusFileWriter::new(temp.path().join("status.json"));

    let status1 = FinderStatus::new(1, "first".to_string());
    writer.write(&status1).unwrap();

    let status2 = FinderStatus::new(2, "second".to_string());
    writer.write(&status2).unwrap();

    let read_back = writer.read().unwrap();
    assert_eq!(read_back.daemon_pid, 2);
    assert_eq!(read_back.timestamp, "second");
}

#[test]
fn test_read_nonexistent_file() {
    let writer = StatusFileWriter::new(PathBuf::from("/nonexistent/status.json"));
    assert!(!writer.exists());
    assert!(writer.read().is_err());
}

#[test]
fn test_no_temp_file_remains_after_write() {
    let temp = tempfile::tempdir().unwrap();
    let writer = StatusFileWriter::new(temp.path().join("status.json"));

    let status = FinderStatus::new(1, "now".to_string());
    writer.write(&status).unwrap();

    // The .tmp file should not exist after atomic rename
    let temp_path = temp.path().join("status.json.tmp");
    assert!(!temp_path.exists());
}

#[test]
fn test_write_produces_primary_and_every_mirror() {
    let temp = tempfile::tempdir().unwrap();
    let primary = temp.path().join("container/status.json");
    let mirror = temp.path().join("host/status.json");
    let writer = StatusFileWriter::new_with_mirrors(primary.clone(), vec![mirror.clone()]);

    let status = sample_status();
    writer.write(&status).unwrap();

    // Both entries must be REAL FILES, not symlinks. `exists()` follows links,
    // so it cannot catch a regression that reinstates the cross-container
    // symlink this whole layout exists to avoid.
    assert!(std::fs::symlink_metadata(&primary)
        .unwrap()
        .file_type()
        .is_file());
    assert!(std::fs::symlink_metadata(&mirror)
        .unwrap()
        .file_type()
        .is_file());
    assert_eq!(
        std::fs::read_to_string(&primary).unwrap(),
        std::fs::read_to_string(&mirror).unwrap()
    );

    // The writer reads back from the primary.
    assert_eq!(writer.read().unwrap(), status);

    // A reader pointed at the mirror sees the same status.
    let mirror_reader = StatusFileWriter::new(mirror);
    assert_eq!(mirror_reader.read().unwrap(), status);
}

#[test]
fn test_mirror_write_failure_does_not_fail_primary_write() {
    let temp = tempfile::tempdir().unwrap();
    let primary = temp.path().join("container/status.json");
    // A regular file where the mirror's parent dir should be makes
    // create_dir_all fail deterministically on every platform.
    let blocker = temp.path().join("blocker");
    std::fs::write(&blocker, "not a directory").unwrap();
    let mirror = blocker.join("status.json");

    let writer = StatusFileWriter::new_with_mirrors(primary.clone(), vec![mirror.clone()]);
    let status = sample_status();
    writer.write(&status).unwrap();

    // The primary is written and readable; the failed mirror is only warned.
    assert!(primary.exists());
    assert_eq!(writer.read().unwrap(), status);
    assert!(
        std::fs::symlink_metadata(&mirror).is_err(),
        "mirror must not exist"
    );
}

#[test]
fn test_remove_symlink_if_present_leaves_regular_file() {
    let temp = tempfile::tempdir().unwrap();
    let file = temp.path().join("status.json");
    std::fs::write(&file, "{}").unwrap();

    assert!(!remove_symlink_if_present(&file).unwrap());
    assert!(file.exists());
}

#[test]
fn test_remove_symlink_if_present_ok_when_missing() {
    let temp = tempfile::tempdir().unwrap();
    assert!(!remove_symlink_if_present(&temp.path().join("absent.json")).unwrap());
}

#[cfg(unix)]
#[test]
fn test_remove_symlink_if_present_removes_symlink() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let target = temp.path().join("target.json");
    std::fs::write(&target, "{}").unwrap();
    let link = temp.path().join("status.json");
    symlink(&target, &link).unwrap();

    assert!(remove_symlink_if_present(&link).unwrap());
    assert!(std::fs::symlink_metadata(&link).is_err());
    assert!(target.exists(), "the symlink target must be untouched");
}

#[cfg(target_os = "macos")]
#[test]
fn test_mirror_write_replaces_existing_symlink_with_real_file() {
    use std::os::unix::fs::symlink;

    let temp = tempfile::tempdir().unwrap();
    let container = temp.path().join("container");
    let host = temp.path().join("host");
    std::fs::create_dir_all(&container).unwrap();
    std::fs::create_dir_all(&host).unwrap();

    let primary = container.join("status.json");
    let mirror = host.join("status.json");

    // Simulate the pre-upgrade layout: the host mirror path is a symlink into
    // the container.
    symlink(&primary, &mirror).unwrap();
    assert!(std::fs::symlink_metadata(&mirror)
        .unwrap()
        .file_type()
        .is_symlink());

    let writer = StatusFileWriter::new_with_mirrors(primary, vec![mirror.clone()]);
    writer.write(&sample_status()).unwrap();

    // The first mirror write replaces the symlink with a real file.
    let meta = std::fs::symlink_metadata(&mirror).unwrap();
    assert!(
        meta.file_type().is_file(),
        "mirror must be a real file, not a symlink, after write"
    );
}

#[cfg(target_os = "macos")]
mod symlink_helper {
    use super::*;
    use std::fs;
    use std::os::unix::fs::symlink;

    fn dirs() -> (tempfile::TempDir, PathBuf, PathBuf) {
        let root = tempfile::tempdir().unwrap();
        let legacy = root.path().join("legacy");
        let group = root.path().join("group");
        fs::create_dir_all(&legacy).unwrap();
        fs::create_dir_all(&group).unwrap();
        (root, legacy, group)
    }

    #[test]
    fn only_the_default_ipc_dir_owns_the_legacy_links() {
        let default = Path::new("/Users/u/Library/Group Containers/g");
        assert!(owns_legacy_links(default, default));
        assert!(!owns_legacy_links(Path::new("/tmp/gsmAbc123/ipc"), default));
    }

    #[test]
    fn creates_fresh_symlink_when_no_legacy_file_exists() {
        let (_root, legacy, group) = dirs();
        let legacy_file = legacy.join("status.json");
        let target_file = group.join("status.json");

        ensure_one_symlink(&legacy_file, &target_file).unwrap();

        let meta = fs::symlink_metadata(&legacy_file).unwrap();
        assert!(meta.file_type().is_symlink());
        assert_eq!(fs::read_link(&legacy_file).unwrap(), target_file);
    }

    #[test]
    fn is_idempotent_when_correct_symlink_already_exists() {
        let (_root, legacy, group) = dirs();
        let legacy_file = legacy.join("status.json");
        let target_file = group.join("status.json");

        symlink(&target_file, &legacy_file).unwrap();
        ensure_one_symlink(&legacy_file, &target_file).unwrap();

        // Still a symlink, still pointing where we expect.
        let meta = fs::symlink_metadata(&legacy_file).unwrap();
        assert!(meta.file_type().is_symlink());
        assert_eq!(fs::read_link(&legacy_file).unwrap(), target_file);
    }

    #[test]
    fn replaces_stale_symlink_pointing_elsewhere() {
        let (_root, legacy, group) = dirs();
        let legacy_file = legacy.join("status.json");
        let target_file = group.join("status.json");
        let other = legacy.join("somewhere-else");

        symlink(&other, &legacy_file).unwrap();
        ensure_one_symlink(&legacy_file, &target_file).unwrap();

        assert_eq!(fs::read_link(&legacy_file).unwrap(), target_file);
    }

    #[test]
    fn renames_aside_when_legacy_is_a_regular_file() {
        let (_root, legacy, group) = dirs();
        let legacy_file = legacy.join("status.json");
        let target_file = group.join("status.json");

        fs::write(&legacy_file, b"old user data").unwrap();
        ensure_one_symlink(&legacy_file, &target_file).unwrap();

        // Legacy path is now a symlink.
        let meta = fs::symlink_metadata(&legacy_file).unwrap();
        assert!(meta.file_type().is_symlink());
        assert_eq!(fs::read_link(&legacy_file).unwrap(), target_file);

        // The original file's contents survive at status.json.user-saved-<stamp>.
        let aside_count = fs::read_dir(&legacy)
            .unwrap()
            .filter_map(|entry| entry.ok())
            .filter(|entry| {
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with("status.json.user-saved-")
            })
            .count();
        assert_eq!(aside_count, 1, "expected one aside file");
    }

    #[test]
    fn ensure_legacy_symlinks_symlinks_only_the_socket() {
        let (_root, legacy, group) = dirs();

        ensure_legacy_symlinks_in(&legacy, &group).unwrap();

        // finder.sock is symlinked into the group container.
        let sock = legacy.join("finder.sock");
        let sock_meta = fs::symlink_metadata(&sock).unwrap();
        assert!(sock_meta.file_type().is_symlink());
        assert_eq!(fs::read_link(&sock).unwrap(), group.join("finder.sock"));

        // status.json is deliberately NOT symlinked; the monitor mirrors a real
        // file there instead.
        assert!(
            fs::symlink_metadata(legacy.join("status.json")).is_err(),
            "status.json must not be symlinked"
        );
    }

    #[test]
    fn ensure_legacy_symlinks_creates_socket_when_legacy_dir_missing() {
        let (_root, legacy, group) = dirs();
        let missing_legacy = legacy.join("finder");
        assert!(!missing_legacy.exists());

        ensure_legacy_symlinks_in(&missing_legacy, &group).unwrap();

        let sock = missing_legacy.join("finder.sock");
        let sock_meta = fs::symlink_metadata(&sock).unwrap();
        assert!(sock_meta.file_type().is_symlink());
        assert_eq!(fs::read_link(&sock).unwrap(), group.join("finder.sock"));
    }
    #[test]
    fn migration_moves_aside_a_directory_at_the_legacy_status_path() {
        let (_root, legacy, group) = dirs();
        let status = legacy.join("status.json");
        fs::create_dir_all(status.join("nested")).unwrap();

        ensure_legacy_symlinks_in(&legacy, &group).unwrap();

        // The directory is gone from the mirror path, so write_atomic's rename
        // can land there instead of failing EISDIR on every write.
        assert!(
            fs::symlink_metadata(&status).is_err(),
            "the blocking directory must be moved out of the way"
        );
        let aside: Vec<_> = fs::read_dir(&legacy)
            .unwrap()
            .filter_map(|e| e.ok())
            .filter(|e| {
                e.file_name()
                    .to_string_lossy()
                    .starts_with("status.json.user-saved-")
            })
            .collect();
        assert_eq!(aside.len(), 1, "contents must be preserved, not deleted");
        assert!(aside[0].path().join("nested").is_dir());

        // And a real mirror write now succeeds at that path.
        let writer =
            StatusFileWriter::new_with_mirrors(group.join("status.json"), vec![status.clone()]);
        writer.write(&sample_status()).unwrap();
        assert!(fs::symlink_metadata(&status).unwrap().file_type().is_file());
    }

    #[test]
    fn migration_leaves_a_real_legacy_status_file_alone() {
        let (_root, legacy, group) = dirs();
        let status = legacy.join("status.json");
        fs::write(&status, "{\"keep\":true}").unwrap();

        ensure_legacy_symlinks_in(&legacy, &group).unwrap();

        assert_eq!(fs::read_to_string(&status).unwrap(), "{\"keep\":true}");
        assert!(fs::symlink_metadata(&status).unwrap().file_type().is_file());
    }

    #[test]
    fn migration_leaves_a_symlinked_legacy_status_alone() {
        let (_root, legacy, group) = dirs();
        let status = legacy.join("status.json");
        let target = group.join("status.json");
        fs::write(&target, "{}").unwrap();
        symlink(&target, &status).unwrap();

        ensure_legacy_symlinks_in(&legacy, &group).unwrap();

        // The mirror write and read_status_snapshot_with already handle links;
        // moving them aside would lose the recovery path they encode.
        assert!(fs::symlink_metadata(&status)
            .unwrap()
            .file_type()
            .is_symlink());
    }
}
