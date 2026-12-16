use std::process::Command;
use tempfile::tempdir;
#[test]
fn cli_catalog_json_and_confirmation() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("profile");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
            .arg("--json")
            .arg("--data-dir")
            .arg(&path)
            .args(args)
            .output()
            .unwrap()
    };
    let empty = run(&["task", "list"]);
    assert!(empty.status.success());
    assert!(!path.exists());
    let add = run(&["task", "add", "Write", "--due", "2024-02-29"]);
    assert!(add.status.success());
    let data: serde_json::Value = serde_json::from_slice(&add.stdout).unwrap();
    assert_eq!(data["data"]["title"], "Write");
    let denied = run(&["task", "delete", "1"]);
    assert!(!denied.status.success());
    let data: serde_json::Value = serde_json::from_slice(&denied.stdout).unwrap();
    assert_eq!(data["error"]["code"], "confirmation_required");
    assert!(run(&["task", "delete", "1", "--yes"]).status.success());
}
