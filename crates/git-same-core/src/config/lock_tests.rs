use super::*;
use crate::test_support::RedirectedConfigDir;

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
