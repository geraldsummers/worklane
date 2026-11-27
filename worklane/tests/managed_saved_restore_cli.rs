use sha2::{Digest, Sha256};
use std::{fs, os::unix::fs::PermissionsExt, path::Path, process::Command};
use worklane_core::{write_lane_spec, AgentKind, LaneSpec, Profile, RuntimeMode, Store, TerminalBackend};

#[test]
fn saved_restore_cli_uses_cold_create_then_exact_cid_without_pi_or_fallback() {
    let root = std::env::temp_dir().join(format!("saved-restore-cli-{}", uuid::Uuid::new_v4()));
    let bin = root.join("bin");
    let data = root.join("data/worklane");
    let home = root.join("home");
    let project = root.join("fixture");
    let sessions = project.join(".local/state/tuios/sessions");
    for dir in [&bin, &data, &home, &sessions] { fs::create_dir_all(dir).unwrap(); }
    let image = format!("sha256:{}", "a".repeat(64));
    let cid = "b".repeat(64);
    let foreign = "c".repeat(64);
    let profile = Profile {
        image: image.clone(), terminal_backend: TerminalBackend::TuiosV3, runtime: RuntimeMode::Systemd,
        network: "none".into(), agent: AgentKind::Pi, embedded_containerfile: false,
        mount_codex_credentials: false, mount_gh_credentials: false, ..Profile::default()
    };
    let mut lane = LaneSpec::new("saved-target".into(), "local".into(), project, profile).unwrap();
    lane.image_digest = Some(image);
    write_lane_spec(&lane).unwrap();
    Store::open(&data.join("worklane-v5.db")).unwrap().save_lane(&lane, "stopped", false).unwrap();
    let state = b"{\"name\":\"saved-target\"}";
    let digest = format!("{:x}", Sha256::digest(state));
    let json_path = sessions.join("saved-target.json");
    fn script(path: &Path, text: &str) {
        fs::write(path, text).unwrap();
        fs::set_permissions(path, fs::Permissions::from_mode(0o700)).unwrap();
    }
    script(&bin.join("id"), "#!/bin/sh\ncase \"$1\" in -un) echo dev;; -u|-g) echo 1000;; *) exit 3;; esac\n");
    script(&bin.join("podman"), format!(r#"#!/bin/sh
printf '%s\n' "$*" >> "$TEST_ROOT/argv"
case "$*" in
 'container exists '*) [ -f "$TEST_ROOT/cold" ]; exit $?;;
 'inspect --format {{{{.State.Status}}}} '*) echo configured;;
 'inspect --format '*'.Id}}}}|'*) echo '{cid}|1';;
 'inspect --format '*io.worklane.id*) echo '{}|saved-target';;
 'image exists '*) exit 0;;
 'create '*) : > "$TEST_ROOT/cold"; echo '{cid}';;
 'start {cid}') : > "$TEST_ROOT/started";;
 'exec '*systemctl*show-environment) exit 0;;
 'exec '*"tuios list-agents -s saved-target --all --json")
   echo '{{"success":true,"session":"saved-target","agents":[{{"session":"saved-target","window_id":"original-pane"}}]}}';;
 *) exit 17;;
esac
"#, lane.id).as_str());
    let run = |args: &[&str]| {
        Command::new(env!("CARGO_BIN_EXE_worklane")).args(["--json", "lane"]).args(args).env_clear()
            .env("XDG_DATA_HOME", root.join("data")).env("HOME", &home).env("XDG_CONFIG_HOME", home.join("config"))
            .env("TEST_ROOT", &root).env("PATH", format!("{}:/usr/bin:/bin", bin.display())).output().unwrap()
    };
    let cap = run(&["saved-restore-protocol"]);
    assert_eq!(serde_json::from_slice::<serde_json::Value>(&cap.stdout).unwrap()["protocol"], "managed-saved-restore-v1");
    let prepare = ["saved-restore-prepare", &lane.id, &digest, "512"];
    assert!(!run(&prepare).status.success()); // Missing state: no cold effect.
    assert!(!root.join("argv").exists());
    fs::write(&json_path, state).unwrap();
    fs::set_permissions(&json_path, fs::Permissions::from_mode(0o600)).unwrap();
    let output = run(&prepare);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!root.join("started").exists());
    assert!(!run(&["open", &lane.id]).status.success());
    assert!(!run(&["saved-restore-start", &lane.id, &foreign, &digest]).status.success());
    assert!(!root.join("started").exists());
    let start = ["saved-restore-start", &lane.id, &cid, &digest];
    let output = run(&start);
    assert!(output.status.success(), "{}", String::from_utf8_lossy(&output.stderr));
    assert!(!run(&start).status.success()); // No repeat dispatch, even with a fake still reporting configured.
    let argv = fs::read_to_string(root.join("argv")).unwrap();
    assert_eq!(argv.lines().filter(|l| l.starts_with("create ")).count(), 1);
    assert_eq!(argv.lines().filter(|l| l.starts_with("start ")).collect::<Vec<_>>(), vec![format!("start {cid}")]);
    assert!(argv.lines().any(|l| l.starts_with("create ") && l.contains("--pull=never") && l.contains("--network none")));
    assert!(!argv.contains("broker.sock") && !argv.contains("start-agent") && !argv.contains("tuios new") && !argv.contains("integration install"));
    fs::remove_dir_all(root).unwrap();
}
