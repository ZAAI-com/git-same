use super::*;

#[test]
fn a_completed_setup_reports_success_and_the_next_step() {
    let lines = result_lines(true);
    assert_eq!(lines.len(), 2);
    assert!(lines[0].contains("Workspace configured successfully"));
    assert!(lines[0].contains('✓'));
    assert_eq!(lines[1], "Run 'gisa sync' to sync your repositories");
}

#[test]
fn a_cancelled_setup_says_so() {
    assert_eq!(result_lines(false), vec!["Setup cancelled".to_string()]);
}

#[test]
fn plain_gisa_setup_shows_summary_lines_but_not_info() {
    use clap::Parser;
    use git_same_core::output::Verbosity;
    let output = crate::cli::Cli::try_parse_from(["git-same", "setup"])
        .unwrap()
        .output();
    assert!(output.shows_summary(), "the result lines print");
    assert_eq!(
        output.verbosity(),
        Verbosity::Quiet,
        "info and success would not"
    );
}
