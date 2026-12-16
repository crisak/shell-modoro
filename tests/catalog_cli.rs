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

#[test]
fn human_output_sanitizes_stored_content_and_warns_before_deletion() {
    let dir = tempdir().unwrap();
    let path = dir.path().join("profile");
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
            .arg("--data-dir")
            .arg(&path)
            .args(args)
            .output()
            .unwrap()
    };
    assert!(run(&["project", "add", "project"]).status.success());
    assert!(run(&["tag", "add", "tag"]).status.success());
    assert!(
        run(&[
            "task",
            "add",
            "task",
            "--project",
            "1",
            "--tag",
            "1",
            "--description",
            "safe\x1b]0;owned\x07\nnext"
        ])
        .status
        .success()
    );
    let db = shell_modoro::storage::open_writable(&path).unwrap();
    db.execute_batch("UPDATE tags SET name='bad'||char(27)||'[31m'; UPDATE projects SET name='bad'||char(155)||'31m'; UPDATE tasks SET title='bad'||char(27)||'[2J';").unwrap();
    drop(db);
    for args in [
        &["task", "show", "1"][..],
        &["task", "list"][..],
        &["project", "show", "1"][..],
        &["tag", "list"][..],
    ] {
        let output = run(args);
        assert!(output.status.success());
        let text = String::from_utf8(output.stdout).unwrap();
        assert!(
            !text.chars().any(|c| c.is_control() && c != '\n'),
            "{text:?}"
        );
        assert!(!text.starts_with('{'));
    }
    let json = Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
        .arg("--json")
        .arg("--data-dir")
        .arg(&path)
        .args(["project", "show", "1"])
        .output()
        .unwrap();
    let value: serde_json::Value = serde_json::from_slice(&json.stdout).unwrap();
    assert!(
        !value["data"]["name"]
            .as_str()
            .unwrap()
            .chars()
            .any(char::is_control)
    );
    for kind in ["task", "project", "tag"] {
        let denied = run(&[kind, "delete", "1"]);
        assert!(!denied.status.success());
        let message = format!(
            "{}{}",
            String::from_utf8_lossy(&denied.stdout),
            String::from_utf8_lossy(&denied.stderr)
        );
        assert!(
            message.contains("associations") && message.contains("history"),
            "{message}"
        );
    }
    assert!(run(&["task", "show", "1"]).status.success());
}

#[test]
fn estimate_and_due_flags_round_trip() {
    let dir = tempdir().unwrap();
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
            .arg("--json")
            .arg("--data-dir")
            .arg(dir.path())
            .args(args)
            .output()
            .unwrap()
    };
    let added = run(&["task", "add", "Test", "--estimate", "4", "--due", "today"]);
    assert!(added.status.success());
    let value: serde_json::Value = serde_json::from_slice(&added.stdout).unwrap();
    assert_eq!(value["data"]["estimate"], 4);
    assert!(value["data"]["due_date"].is_string());
    let updated = run(&["task", "update", "1", "--clear-estimate", "--due", "none"]);
    assert!(updated.status.success());
    let value: serde_json::Value = serde_json::from_slice(&updated.stdout).unwrap();
    assert!(value["data"]["estimate"].is_null());
    assert!(value["data"]["due_date"].is_null());
    assert!(
        !run(&["task", "add", "Invalid", "--estimate", "10000"])
            .status
            .success()
    );
}
