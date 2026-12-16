use std::path::Path;
use std::process::Command;

use serde_json::Value;
use shell_modoro::{backup, catalog, session};

#[test]
fn replacement_round_trip_and_failed_import_preserve_data() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("source");
    let destination = root.path().join("destination");
    let snapshot = root.path().join("backup.json");
    let bad = root.path().join("bad.json");
    let input = |title: &str| catalog::TaskInput {
        title: title.to_owned(),
        ..Default::default()
    };
    catalog::add_task(&source, input("Copied")).unwrap();
    catalog::add_task(&destination, input("Original")).unwrap();
    session::set_preference(&source, "sound", Some("false")).unwrap();
    backup::export(&source, &snapshot, false).unwrap();
    assert!(backup::export(&source, &snapshot, false).is_err());
    let mut json: Value = serde_json::from_slice(&std::fs::read(&snapshot).unwrap()).unwrap();
    json["tasks"][0]["project_id"] = serde_json::json!(917);
    std::fs::write(&bad, json.to_string()).unwrap();
    assert!(backup::import(&destination, &bad).is_err());
    assert_eq!(tasks(&destination), ["Original"]);
    let recovery = backup::import(&destination, &snapshot).unwrap();
    assert_eq!(tasks(&destination), ["Copied"]);
    assert_eq!(
        session::preferences(&destination).unwrap()["sound"],
        "false"
    );
    backup::import(&destination, &recovery).unwrap();
    assert_eq!(tasks(&destination), ["Original"]);
}

fn tasks(profile: &Path) -> Vec<String> {
    catalog::list_tasks(profile, &Default::default())
        .unwrap()
        .into_iter()
        .map(|task| task.title)
        .collect()
}

#[test]
fn running_backup_imports_paused_and_replacement_rejects_live_timer() {
    let root = tempfile::tempdir().unwrap();
    let source = root.path().join("live");
    let destination = root.path().join("restored");
    let snapshot = root.path().join("backup.json");
    let now = session::Clock::system().unwrap();
    session::command(&source, "start", None, &now).unwrap();
    backup::export(&source, &snapshot, false).unwrap();
    assert!(backup::import(&source, &snapshot).is_err());
    backup::import(&destination, &snapshot).unwrap();
    assert_eq!(
        session::status(&destination, &now).unwrap()["status"],
        "paused"
    );
}

#[test]
fn detached_worker_remains_available_across_processes() {
    let dir = tempfile::tempdir().unwrap();
    let profile = dir.path();
    struct Stop<'a>(&'a Path);
    impl Drop for Stop<'_> {
        fn drop(&mut self) {
            let _ = run(self.0, &["daemon", "stop"]);
        }
    }
    let _stop = Stop(profile);
    assert_eq!(run(profile, &["daemon", "status"])["running"], false);
    assert_eq!(run(profile, &["timer", "start"])["status"], "running");
    assert_eq!(run(profile, &["daemon", "status"])["running"], true);
    assert_eq!(run(profile, &["daemon", "start"])["running"], true);
    assert_eq!(run(profile, &["daemon", "stop"])["running"], false);
    assert_eq!(run(profile, &["timer", "status"])["status"], "running");
}

fn run(profile: &Path, args: &[&str]) -> Value {
    let output = Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
        .arg("--data-dir")
        .arg(profile)
        .arg("--json")
        .args(args)
        .output()
        .unwrap();
    assert!(output.status.success(), "{:?}", output);
    serde_json::from_slice::<Value>(&output.stdout).unwrap()["data"].clone()
}
