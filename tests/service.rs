#[cfg(unix)]
#[test]
fn worker_unit_binds_the_profile_and_checks_that_it_started() {
    use std::fs;
    use std::os::unix::fs::PermissionsExt;
    use std::process::Command;

    use serde_json::Value;

    let root = tempfile::tempdir().unwrap();
    let bin = root.path().join("bin");
    let config = root.path().join("config");
    let data = root.path().join("profile data");
    fs::create_dir(&bin).unwrap();
    let systemctl = bin.join("systemctl");
    fs::write(&systemctl, "#!/bin/sh\nexit 0\n").unwrap();
    fs::set_permissions(&systemctl, fs::Permissions::from_mode(0o700)).unwrap();
    let run = |args: &[&str]| {
        let output = Command::new(env!("CARGO_BIN_EXE_shell-modoro"))
            .env("PATH", &bin)
            .env("XDG_CONFIG_HOME", &config)
            .env("XDG_DATA_HOME", &data)
            .arg("--json")
            .args(args)
            .output()
            .unwrap();
        let body: Value = serde_json::from_slice(&output.stdout).unwrap();
        (output.status.success(), body)
    };
    assert!(run(&["integration", "install", "systemd"]).0);
    let unit = fs::read_to_string(config.join("systemd/user/shell-modoro.service")).unwrap();
    let expected = format!("--data-dir \"{}/shell-modoro\" daemon run", data.display());
    assert!(unit.contains(&expected), "{unit}");

    let (success, body) = run(&["daemon", "start"]);
    assert!(!success, "{body}");
    assert_eq!(body["error"]["code"], "worker_error");
    assert_eq!(run(&["daemon", "status"]).1["data"]["running"], false);
}
