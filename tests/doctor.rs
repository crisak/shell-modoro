use std::process::Command;

use serde_json::{Value, json};

#[test]
fn doctor_reports_an_isolated_path_without_creating_it() {
    let root = tempfile::tempdir().unwrap();
    let profile = root.path().join("profile");
    let output = Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
        .args(["doctor", "--json", "--data-dir"])
        .arg(&profile)
        .output()
        .unwrap();

    assert!(output.status.success());
    assert!(output.stderr.is_empty());
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["version"], 1);
    assert_eq!(response["data"]["data_dir"], json!(profile));
    assert_eq!(
        response["data"]["database_path"],
        json!(profile.join("shell-modoro.sqlite3"))
    );
    assert!(response["error"].is_null());
    assert!(!profile.exists());
}

#[test]
fn invalid_arguments_use_the_json_error_envelope() {
    let output = Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
        .args(["typo", "--json"])
        .output()
        .unwrap();

    assert_eq!(output.status.code(), Some(2));
    assert!(output.stderr.is_empty());
    let response: Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["version"], 1);
    assert!(response["data"].is_null());
    assert_eq!(response["error"]["code"], "invalid_arguments");
}
