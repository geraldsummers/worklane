use std::{
    env, fs,
    io::Write,
    path::{Path, PathBuf},
    process::{Command, Stdio},
};
use worklane_core::{
    write_lane_spec, AgentKind, LaneSpec, Profile, RuntimeMode, Store, TerminalBackend,
};

mod managed_saved_restore_cli;

const SMOKE_ID: &str = "00000000-0000-4000-8000-000000000001";
const REGISTRY_ONLY_ID: &str = "00000000-0000-4000-8000-000000000002";
const STALE_ID: &str = "00000000-0000-4000-8000-000000000003";
const STALE_FORGET_ID: &str = "00000000-0000-4000-8000-000000000004";
const REMOTE_ID: &str = "00000000-0000-4000-8000-000000000005";

fn temp(name: &str) -> PathBuf {
    let path = env::temp_dir().join(format!("worklane-cli-{name}-{}", std::process::id()));
    let _ = fs::remove_dir_all(&path);
    fs::create_dir_all(&path).unwrap();
    fs::create_dir_all(path.join("data/credentials/codex")).unwrap();
    fs::create_dir_all(path.join("data/credentials/gh")).unwrap();
    fs::write(
        path.join("data/credentials/codex/auth.json"),
        "test-codex-auth",
    )
    .unwrap();
    fs::write(path.join("data/credentials/gh/hosts.yml"), "test-gh-auth").unwrap();
    path
}

fn run(binary: &str, data: &Path, bin: &Path, args: &[&str]) -> String {
    let output = Command::new(binary)
        .args(args)
        .env("XDG_DATA_HOME", data)
        .env("CODEX_HOME", data.join("credentials/codex"))
        .env("GH_CONFIG_DIR", data.join("credentials/gh"))
        .env(
            "PATH",
            format!("{}:{}", bin.display(), env::var("PATH").unwrap()),
        )
        .output()
        .unwrap();
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    String::from_utf8(output.stdout).unwrap()
}

fn run_failure(binary: &str, data: &Path, bin: &Path, args: &[&str]) -> String {
    let output = Command::new(binary)
        .args(args)
        .env("XDG_DATA_HOME", data)
        .env("CODEX_HOME", data.join("credentials/codex"))
        .env("GH_CONFIG_DIR", data.join("credentials/gh"))
        .env(
            "PATH",
            format!("{}:{}", bin.display(), env::var("PATH").unwrap()),
        )
        .output()
        .unwrap();
    assert!(!output.status.success(), "command unexpectedly succeeded");
    String::from_utf8(output.stderr).unwrap()
}

fn run_failure_with_input(
    binary: &str,
    data: &Path,
    bin: &Path,
    args: &[&str],
    input: &[u8],
) -> String {
    let mut child = Command::new(binary)
        .args(args)
        .env("XDG_DATA_HOME", data)
        .env("CODEX_HOME", data.join("credentials/codex"))
        .env("GH_CONFIG_DIR", data.join("credentials/gh"))
        .env(
            "PATH",
            format!("{}:{}", bin.display(), env::var("PATH").unwrap()),
        )
        .stdin(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    let output = child.wait_with_output().unwrap();
    assert!(!output.status.success(), "command unexpectedly succeeded");
    String::from_utf8(output.stderr).unwrap()
}

fn run_with_input(binary: &str, data: &Path, bin: &Path, input: &[u8]) -> std::process::Output {
    let mut child = Command::new(binary)
        .arg("executor")
        .env("XDG_DATA_HOME", data)
        .env("CODEX_HOME", data.join("credentials/codex"))
        .env("GH_CONFIG_DIR", data.join("credentials/gh"))
        .env(
            "PATH",
            format!("{}:{}", bin.display(), env::var("PATH").unwrap()),
        )
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .spawn()
        .unwrap();
    child.stdin.take().unwrap().write_all(input).unwrap();
    child.wait_with_output().unwrap()
}

#[test]
fn opted_in_tuios_start_open_attach_and_failures_never_route_to_herdr() {
    let root = temp("tuios-lifecycle");
    let data = root.join("data");
    let bin = root.join("bin");
    let project = root.join("project");
    fs::create_dir_all(&bin).unwrap();
    fs::create_dir_all(&project).unwrap();
    let profile = Profile {
        image: "custom-tuios:test".into(),
        agent: AgentKind::Pi,
        embedded_containerfile: false,
        runtime: RuntimeMode::PodmanInit,
        terminal_backend: TerminalBackend::TuiosV3,
        mount_codex_credentials: false,
        mount_gh_credentials: false,
        ..Profile::default()
    };
    let spec = LaneSpec::new("tuios-test".into(), "local".into(), project, profile).unwrap();
    write_lane_spec(&spec).unwrap();
    let database = data.join("worklane/worklane-v5.db");
    fs::create_dir_all(database.parent().unwrap()).unwrap();
    Store::open(&database)
        .unwrap()
        .save_lane(&spec, "running", false)
        .unwrap();
    let podman = bin.join("podman");
    fs::write(
        &podman,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$0.log"
case "$*" in
  "container exists "*) exit 0 ;;
  *"{{.State.Status}}"*) printf 'running\n' ;;
  *"{{.State.StartedAt}}"*) printf '2026-01-01T00:00:00Z\n' ;;
  *"io.worklane.id"*) cat "$0.owner" ;;
  *"io.worklane.config-sha256"*) printf '<no value>\n' ;;
  "diff "*) : ;;
  *"tuios session-info -s tuios-test --json"*)
    if test -e "$0.bad-info"; then printf 'not-json\n'; else printf '{"name":"tuios-test"}\n'; fi ;;
  *"tuios list-agents -s tuios-test --all --json"*)
    if test -e "$0.pi-started"; then
      printf '{"success":true,"session":"tuios-test","agents":[{"session":"tuios-test","window_id":"window-private","name":"worklane-pi","harness_id":"pi","identity":"report","state":"idle"}]}\n'
    else printf '{"success":true,"session":"tuios-test","agents":[]}\n'; fi ;;
  *"tuios start-agent pi -s tuios-test "*)
    case "$*" in *" --provider openai --model gpt-6-sol"*) : ;; *) exit 24 ;; esac
    : > "$0.pi-started"
    printf '{"success":true,"session":"tuios-test","name":"worklane-pi","agent":"pi","outcome":"ready","ready":true,"state":"idle","window_id":"window-private","command":"/usr/local/bin/pi --provider openai --model gpt-6-sol"}\n' ;;
  *"tuios get-agent-state -s tuios-test -w window-private --json"*)
    printf '{"success":true,"window_id":"window-private","harness_id":"pi","identity":"report","state":"idle"}\n' ;;
  *"tuios get-window window-private -s tuios-test --json"*)
    printf '{"success":true,"window_id":"window-private","pid":52,"tty":"/dev/pts/1","agent_state":"idle"}\n' ;;
  *"python3 -c "*)
    printf '{"pid":52,"tty":"/dev/pts/1","fd0":"/dev/pts/1","argv0":"pi","exe":"node","parent":"tuios","boot_id":"private-boot","start_ticks":12345}\n' ;;
  "exec --user "*)
    case "$*" in
      *"tuios new"*)
        if test -e "$0.fail"; then printf 'injected TUIOS failure\n' >&2; exit 23; fi ;;
    esac
    ;;
  "exec -it "*) : ;;
  *) printf 'unexpected podman call: %s\n' "$*" >&2; exit 1 ;;
esac
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&podman, fs::Permissions::from_mode(0o755)).unwrap();
    }
    fs::write(
        bin.join("podman.owner"),
        format!("{}|{}\n", spec.id, spec.session_name),
    )
    .unwrap();
    let binary = env!("CARGO_BIN_EXE_worklane");
    let selected = ["--json", "lane", "start", "tuios-test"];
    assert!(run(binary, &data, &bin, &selected).contains("running"));
    let opened = run(
        binary,
        &data,
        &bin,
        &["--json", "lane", "open", "tuios-test"],
    );
    assert!(opened.contains("\"name\":\"tuios-test\""), "{opened}");
    let log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(log.contains("tuios new"));
    assert!(log.contains("tuios start-agent pi -s tuios-test"));
    assert!(log.contains("--provider openai --model gpt-6-sol"));
    assert!(log.contains("tuios integration install pi --no-skill"));
    assert!(log.contains(" install -d -m 0700 -o "));
    assert!(log.contains("tuios session-info -s tuios-test --json"));
    assert!(!log.to_lowercase().contains("herdr"));
    let upgrade_error = run_failure(binary, &data, &bin, &["lane", "upgrade", "tuios-test"]);
    assert!(upgrade_error.contains("refusing the legacy image rebuild path"));
    assert!(!fs::read_to_string(podman.with_extension("log"))
        .unwrap()
        .contains("build"));

    fs::write(podman.with_extension("log"), "").unwrap();
    assert!(run(binary, &data, &bin, &["lane", "attach", "tuios-test"]).is_empty());
    let log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(log.contains("tuios attach tuios-test"), "{log}");
    assert!(!log.to_lowercase().contains("herdr"));
    let before = Store::open(&database)
        .unwrap()
        .lane("tuios-test")
        .unwrap()
        .last_attached;
    fs::write(podman.with_extension("fail"), "").unwrap();
    fs::write(podman.with_extension("log"), "").unwrap();
    let error = run_failure(binary, &data, &bin, &["lane", "attach", "tuios-test"]);
    assert!(error.contains("TUIOS session bootstrap failed"), "{error}");
    assert!(error.contains("injected TUIOS failure"), "{error}");
    let log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(!log.lines().any(|line| line.starts_with("exec -it")));
    assert!(!log.to_lowercase().contains("herdr"));
    assert_eq!(
        Store::open(&database)
            .unwrap()
            .lane("tuios-test")
            .unwrap()
            .last_attached,
        before
    );
    let open_error = run_failure(binary, &data, &bin, &["lane", "open", "tuios-test"]);
    assert!(
        open_error.contains("TUIOS session bootstrap failed"),
        "{open_error}"
    );
    let start_error = run_failure(binary, &data, &bin, &["lane", "start", "tuios-test"]);
    assert!(
        start_error.contains("TUIOS session bootstrap failed"),
        "{start_error}"
    );
    assert_eq!(
        Store::open(&database)
            .unwrap()
            .lane("tuios-test")
            .unwrap()
            .last_attached,
        before
    );
    fs::write(podman.with_extension("log"), "").unwrap();
    assert!(run(
        binary,
        &data,
        &bin,
        &["lane", "attach", "tuios-test", "--shell"]
    )
    .is_empty());
    let log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(!log.contains("systemd-run")); // Podman-init uses a plain login shell.
    assert!(log.contains(" zsh -l"), "{log}");
    assert!(!log.to_lowercase().contains("herdr"));
    assert!(!log.contains("tuios new"));
    fs::remove_file(podman.with_extension("fail")).unwrap();
    let before_open = Store::open(&database)
        .unwrap()
        .lane("tuios-test")
        .unwrap()
        .last_attached;
    fs::write(podman.with_extension("bad-info"), "").unwrap();
    let error = run_failure(binary, &data, &bin, &["lane", "open", "tuios-test"]);
    assert!(
        error.contains("TUIOS returned invalid session info"),
        "{error}"
    );
    assert_eq!(
        Store::open(&database)
            .unwrap()
            .lane("tuios-test")
            .unwrap()
            .last_attached,
        before_open // --shell updated this; open failure must leave it unchanged.
    );
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn upgrade_progress_events_do_not_mix_with_the_json_result() {
    let root = temp("upgrade-progress");
    let output = Command::new(env!("CARGO_BIN_EXE_worklane"))
        .args(["--json", "lane", "upgrade", "--all"])
        .env("XDG_DATA_HOME", root.join("data"))
        .env("WORKLANE_EVENT_STREAM", "1")
        .output()
        .unwrap();
    assert!(output.status.success());
    let result: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(result, serde_json::json!([]));
    let events: Vec<serde_json::Value> = String::from_utf8(output.stderr)
        .unwrap()
        .lines()
        .map(|line| serde_json::from_str(line).unwrap())
        .collect();
    assert!(!events.is_empty());
    assert_eq!(events[0]["phase"], "planning-upgrade");
    assert!(events[0]["message"].as_str().unwrap().contains("0 lanes"));
    assert!(events[0]["operation_id"].as_str().is_some());
    for event in &events {
        assert_eq!(event["operation_id"], events[0]["operation_id"]);
        assert!(event["elapsed_ms"].is_u64());
    }
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn executor_returns_correlated_success_and_error_envelopes() {
    let root = temp("executor-envelope");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    fs::create_dir_all(&bin_dir).unwrap();
    let binary = env!("CARGO_BIN_EXE_worklane");
    let success_id = "00000000-0000-4000-8000-000000000091";
    let success = serde_json::to_vec(&serde_json::json!({
        "protocol_version": 5,
        "request_id": success_id,
        "args": ["host", "list"]
    }))
    .unwrap();
    let output = run_with_input(binary, &data, &bin_dir, &success);
    assert!(output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["request_id"], success_id);
    assert_eq!(response["success"], true);
    assert_eq!(response["payload"], serde_json::json!([]));

    let failure_id = "00000000-0000-4000-8000-000000000092";
    let failure = serde_json::to_vec(&serde_json::json!({
        "protocol_version": 5,
        "request_id": failure_id,
        "args": ["lane", "inspect", "missing"]
    }))
    .unwrap();
    let output = run_with_input(binary, &data, &bin_dir, &failure);
    assert!(output.status.success());
    let response: serde_json::Value = serde_json::from_slice(&output.stdout).unwrap();
    assert_eq!(response["request_id"], failure_id);
    assert_eq!(response["success"], false);
    assert_eq!(response["error"]["code"], "executor-command-failed");
    assert!(response["error"]["message"]
        .as_str()
        .unwrap()
        .contains("no lane"));

    let nested = serde_json::to_vec(&serde_json::json!({
        "protocol_version": 5,
        "request_id": "00000000-0000-4000-8000-000000000093",
        "args": ["executor"]
    }))
    .unwrap();
    let output = run_with_input(binary, &data, &bin_dir, &nested);
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("nested executor"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn previous_executor_protocol_is_rejected_before_dispatch() {
    let root = temp("executor-protocol");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    fs::create_dir_all(&bin_dir).unwrap();
    let binary = env!("CARGO_BIN_EXE_worklane");
    let payload = serde_json::to_vec(&serde_json::json!({
        "protocol_version": 4,
        "request_id": "00000000-0000-4000-8000-000000000099",
        "args": ["host", "add", "should-not-exist", "--ssh", "dev@example.test"]
    }))
    .unwrap();

    let error = run_failure_with_input(binary, &data, &bin_dir, &["executor"], &payload);
    assert!(error.contains("executor protocol mismatch"));
    assert!(!run(binary, &data, &bin_dir, &["--json", "host", "list"]).contains("should-not-exist"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn canonical_registry_requires_an_explicit_clean_start() {
    let root = temp("registry-generation");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    let worklane_data = data.join("worklane");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&worklane_data).unwrap();
    let old_database = worklane_data.join("worklane.db");
    fs::write(&old_database, b"previous registry remains untouched").unwrap();
    let binary = env!("CARGO_BIN_EXE_worklane");

    assert!(
        run_failure(binary, &data, &bin_dir, &["--json", "lane", "list"])
            .contains("registry init --fresh")
    );
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "registry", "init", "--fresh"]
    )
    .contains("initialized"));
    assert_eq!(
        run(binary, &data, &bin_dir, &["--json", "lane", "list"]).trim(),
        "[]"
    );
    assert_eq!(
        fs::read(&old_database).unwrap(),
        b"previous registry remains untouched"
    );
    assert!(worklane_data.join("worklane-v5.db").exists());
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn local_lifecycle_uses_podman_and_preserves_project() {
    let root = temp("lifecycle");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    let project = root.join("project");
    let default_project = root.join("default-project");
    let registry_project = root.join("registry-project");
    let stale_project = root.join("stale-project");
    let stale_forget_project = root.join("stale-forget-project");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&project).unwrap();
    fs::create_dir_all(&default_project).unwrap();
    fs::create_dir_all(&registry_project).unwrap();
    fs::create_dir_all(&stale_project).unwrap();
    fs::create_dir_all(&stale_forget_project).unwrap();
    let podman = bin_dir.join("podman");
    fs::write(
        &podman,
        r#"#!/bin/sh
printf '%s\n' "$*" >> "$0.log"
case "$1:$2" in
  image:exists|pull:*|build:-f) exit 0 ;;
  run:--rm)
    case "$*" in
      *"/etc/worklane/codex-version"*) printf '0.157.0\n' ;;
      *"/usr/local/bin/codex-real"*)
        if test -e "$0.version-mismatch"; then printf 'codex-cli 0.155.1\n'; else printf 'codex-cli 0.157.0\n'; fi
        ;;
      *) exit 1 ;;
    esac
    exit 0
    ;;
  container:exists) test -e "$0.container.$3"; exit $? ;;
  stop:*) printf 'exited\n' > "$0.state.$2"; exit 0 ;;
  start:*) printf 'running\n' > "$0.state.$2"; exit 0 ;;
  rm:-f) rm -f "$0.container.$3" "$0.state.$3" "$0.owner.$3" "$0.config.$3"; exit 0 ;;
  rename:*)
    mv "$0.container.$2" "$0.container.$3"
    mv "$0.state.$2" "$0.state.$3"
    mv "$0.owner.$2" "$0.owner.$3"
    mv "$0.config.$2" "$0.config.$3"
    exit 0
    ;;
  exec:--user)
    failure="$(cat "$0.fail" 2>/dev/null || true)"
    case "$failure:$*" in
      shell:*WORKLANE_GIT_DIFF_PANE*|herdr:*herdr-*-integration-v1*)
        printf 'injected bootstrap failure\n' >&2
        exit 23
        ;;
    esac
    case "$*" in
      *"systemctl --user is-active worklane-herdr.service"*) printf 'active\n' ;;
    esac
    exit 0
    ;;
  exec:-it)
    test "$(cat "$0.fail" 2>/dev/null || true)" != attach
    exit $?
    ;;
  run:-d)
    name=''
    lane_id=''
    lane_name=''
    config_hash=''
    while test $# -gt 0; do
      case "$1" in
        --name) name=$2; shift 2 ;;
        --label)
          case "$2" in
            io.worklane.id=*) lane_id=${2#io.worklane.id=} ;;
            io.worklane.name=*) lane_name=${2#io.worklane.name=} ;;
            io.worklane.config-sha256=*) config_hash=${2#io.worklane.config-sha256=} ;;
          esac
          shift 2
          ;;
        *) shift ;;
      esac
    done
    touch "$0.container.$name"
    printf 'running\n' > "$0.state.$name"
    printf '%s|%s\n' "$lane_id" "$lane_name" > "$0.owner.$name"
    printf '%s\n' "$config_hash" > "$0.config.$name"
    exit 0
    ;;
  image:inspect) printf 'sha256:test-image\n'; exit 0 ;;
  inspect:--format)
    for name do :; done
    test -e "$0.container.$name" || exit 1
    case "$3" in
      *config-sha256*) cat "$0.config.$name" ;;
      *Labels*) cat "$0.owner.$name" ;;
      *StartedAt*) printf '2026-08-02 10:00:00 +1000 AEST\n' ;;
      *) cat "$0.state.$name" ;;
    esac
    exit 0
    ;;
  diff:*) exit 0 ;;
  *) exit 0 ;;
esac
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&podman, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let gh = bin_dir.join("gh");
    fs::write(
        &gh,
        r#"#!/bin/sh
case "$*" in
  "auth token --hostname github.com")
    printf '%s\n' 'gho_lane_test_token'
    exit 0
    ;;
esac
printf 'unexpected gh invocation: %s\n' "$*" >&2
exit 1
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&gh, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let binary = env!("CARGO_BIN_EXE_worklane");
    let project_arg = project.to_string_lossy().to_string();
    let gh_credentials = data.join("credentials/gh/hosts.yml");
    fs::remove_file(&gh_credentials).unwrap();
    let credential_error = run_failure(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "smoke",
            "--project",
            &project_arg,
            "--id",
            SMOKE_ID,
        ],
    );
    assert!(credential_error.contains("GitHub CLI credentials were not found"));
    assert!(credential_error.contains("authenticate on host 'local'"));
    assert!(credential_error.contains("disable the corresponding credential mount"));
    fs::write(
        &gh_credentials,
        "github.com:\n    git_protocol: https\n    users:\n        octocat:\n    user: octocat\n",
    )
    .unwrap();
    let created = run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "smoke",
            "--project",
            &project_arg,
            "--id",
            SMOKE_ID,
        ],
    );
    assert!(created.contains("\"state\":\"running\""));
    assert!(created.contains("\"runtime\":\"systemd\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "smoke",
            "--project",
            &project_arg,
            "--id",
            SMOKE_ID,
        ],
    )
    .contains("\"state\":\"running\""));
    let manifest = fs::read_to_string(project.join(".worklane/lane.toml")).unwrap();
    assert!(manifest.contains("schema_version = 5"));
    assert!(manifest.contains(&format!("id = \"{SMOKE_ID}\"")));
    assert!(manifest.contains(&format!("container_name = \"worklane-smoke-{SMOKE_ID}\"")));
    assert!(manifest.contains("session_name = \"smoke\""));
    assert!(manifest.contains("mount_codex_credentials = true"));
    assert!(manifest.contains("mount_gh_credentials = true"));
    assert!(manifest.contains("runtime = \"systemd\""));
    assert!(!manifest.contains("host ="));
    assert!(!manifest.contains("project_path ="));
    let create_log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(create_log.contains(&format!("--name worklane-smoke-{SMOKE_ID}")));
    assert!(create_log.contains(&format!("--label io.worklane.id={SMOKE_ID}")));
    assert!(create_log.contains("--label io.worklane.name=smoke"));
    assert!(create_log.contains("--label io.worklane.config-sha256="));
    assert!(create_log.contains("--systemd=always --cgroupns=private --user=0"));
    assert!(!create_log.contains("--init"));
    assert!(create_log.contains("--workdir /home/dev"));
    assert!(create_log.contains(&format!(
        "src={},dst=/run/worklane-host-codex,ro=true",
        data.join("credentials/codex").display()
    )));
    assert!(create_log.contains(&format!(
        "src={},dst=/home/dev/.config/gh/hosts.yml,rw=true",
        data.join(format!("worklane/credentials/gh/{SMOKE_ID}.hosts.yml"))
            .display()
    )));
    let managed_gh = data.join(format!("worklane/credentials/gh/{SMOKE_ID}.hosts.yml"));
    let managed_gh_contents = fs::read_to_string(&managed_gh).unwrap();
    let managed_gh_json: serde_json::Value = serde_json::from_str(&managed_gh_contents).unwrap();
    assert_eq!(
        managed_gh_json["github.com"]["users"]["octocat"]["oauth_token"],
        "gho_lane_test_token"
    );
    assert_eq!(managed_gh_json["github.com"]["user"], "octocat");
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        assert_eq!(
            fs::metadata(&managed_gh).unwrap().permissions().mode() & 0o777,
            0o600
        );
    }
    assert_eq!(
        fs::read_link(project.join(".codex/auth.json")).unwrap(),
        Path::new("/run/worklane-host-codex/auth.json")
    );
    assert_eq!(
        fs::metadata(project.join(".config/gh/hosts.yml"))
            .unwrap()
            .len(),
        0
    );
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "defaults",
            "--project",
            &default_project.to_string_lossy(),
        ]
    )
    .contains("\"state\":\"running\""));
    let default_lane = run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "inspect", "defaults"],
    );
    assert!(default_lane.contains("\"build_context\":"));
    assert!(run(binary, &data, &bin_dir, &["--json", "lane", "list"]).contains("smoke"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "diff", "smoke"]
    )
    .contains("diff"));
    let diff = run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "diff", "smoke"],
    );
    assert!(diff.contains(&format!("\"lane_id\":\"{SMOKE_ID}\"")));
    assert!(diff.contains("\"lane_name\":\"smoke\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "stop", "smoke"]
    )
    .contains("exited"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "refresh", "--all"]
    )
    .contains("\"state\":\"exited\""));
    fs::write(podman.with_extension("version-mismatch"), "").unwrap();
    assert!(run_failure(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "upgrade", "smoke", "--force"]
    )
    .contains("Codex version mismatch"));
    assert!(podman
        .with_extension(format!("container.worklane-smoke-{SMOKE_ID}"))
        .exists());
    fs::remove_file(podman.with_extension("version-mismatch")).unwrap();
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "upgrade", "smoke", "--force"]
    )
    .contains("\"state\":\"exited\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "start", "smoke"]
    )
    .contains("running"));
    fs::write(podman.with_extension("log"), "").unwrap();
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "start", "smoke"]
    )
    .contains("running"));
    let start_log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(!start_log.lines().any(|line| line.starts_with("rm -f")));
    assert!(!start_log.lines().any(|line| line.starts_with("run -d")));
    // Failed helper installation, Herdr setup, and PTY entry must not record an attach.
    let before: serde_json::Value = serde_json::from_str(&run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "inspect", "smoke"],
    ))
    .unwrap();
    for (failure, message) in [
        ("shell", "lane zsh bootstrap failed"),
        (
            "herdr",
            "Herdr Codex integration bootstrap failed: injected bootstrap failure",
        ),
        ("attach", "attach failed"),
    ] {
        fs::write(podman.with_extension("fail"), failure).unwrap();
        fs::write(podman.with_extension("log"), "").unwrap();
        let error = run_failure(binary, &data, &bin_dir, &["lane", "attach", "smoke"]);
        assert!(error.contains(message), "{error}");
        let log = fs::read_to_string(podman.with_extension("log")).unwrap();
        if failure != "attach" {
            assert!(!log.lines().any(|line| line.starts_with("exec -it")));
        }
        let after: serde_json::Value = serde_json::from_str(&run(
            binary,
            &data,
            &bin_dir,
            &["--json", "lane", "inspect", "smoke"],
        ))
        .unwrap();
        assert_eq!(
            after["spec"]["last_attached"],
            before["spec"]["last_attached"]
        );
        assert_eq!(after["state"], "running");
    }
    fs::remove_file(podman.with_extension("fail")).unwrap();
    assert!(run(binary, &data, &bin_dir, &["lane", "attach", "smoke"]).is_empty());
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["lane", "attach", "smoke", "--shell"]
    )
    .is_empty());
    let attach_log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert!(attach_log
        .lines()
        .any(|line| line.starts_with("exec -it --user dev --workdir /home/dev ")));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "upgrade", "smoke", "--force"]
    )
    .contains("running"));
    fs::write(podman.with_extension("log"), "").unwrap();
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "upgrade",
            "--all",
            "--force",
            "--no-cache",
        ]
    )
    .contains("running"));
    let full_upgrade_log = fs::read_to_string(podman.with_extension("log")).unwrap();
    assert_eq!(
        full_upgrade_log
            .lines()
            .filter(|line| line.starts_with("build "))
            .count(),
        1
    );
    assert!(full_upgrade_log
        .lines()
        .any(|line| line.starts_with("build --pull=always --no-cache ")));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "registry-only",
            "--project",
            &registry_project.to_string_lossy(),
            "--id",
            REGISTRY_ONLY_ID,
        ],
    )
    .contains("\"state\":\"running\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "forget", "registry-only"]
    )
    .contains("forgot"));
    assert!(!run(binary, &data, &bin_dir, &["--json", "lane", "list"]).contains("registry-only"));
    let registry_manifest = registry_project.join(".worklane/lane.toml");
    let canonical_manifest = fs::read_to_string(&registry_manifest).unwrap();
    fs::write(
        &registry_manifest,
        canonical_manifest.replace(REGISTRY_ONLY_ID, "not-a-uuid"),
    )
    .unwrap();
    assert!(run_failure(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "import",
            &registry_project.to_string_lossy(),
        ],
    )
    .contains("lane ID must be a canonical UUID"));
    fs::write(
        &registry_manifest,
        format!("version = 2\n{canonical_manifest}"),
    )
    .unwrap();
    assert!(run_failure(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "import",
            &registry_project.to_string_lossy(),
        ],
    )
    .contains("unknown field `version`"));
    fs::write(&registry_manifest, canonical_manifest).unwrap();
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "import",
            &registry_project.to_string_lossy(),
        ],
    )
    .contains("registry-only"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "forget", "registry-only"]
    )
    .contains("forgot"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "stale",
            "--project",
            &stale_project.to_string_lossy(),
            "--id",
            STALE_ID,
        ],
    )
    .contains("\"state\":\"running\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "rename", "stale", "stale-renamed"]
    )
    .contains("stale-renamed"));
    assert!(
        fs::read_to_string(stale_project.join(".worklane/lane.toml"))
            .unwrap()
            .contains("name = \"stale-renamed\"")
    );
    let renamed_manifest = fs::read_to_string(stale_project.join(".worklane/lane.toml")).unwrap();
    assert!(renamed_manifest.contains("session_name = \"stale\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "rename", "stale-renamed", "stale-renamed"]
    )
    .contains("stale-renamed"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "delete", "stale-renamed"]
    )
    .contains("deleted"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "delete", "stale-renamed"]
    )
    .contains("already_complete"));
    assert!(!run(binary, &data, &bin_dir, &["--json", "lane", "list"]).contains("stale-renamed"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "stale-forget",
            "--project",
            &stale_forget_project.to_string_lossy(),
            "--id",
            STALE_FORGET_ID,
        ],
    )
    .contains("\"state\":\"running\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "rename",
            "stale-forget",
            "stale-forget-renamed"
        ]
    )
    .contains("stale-forget-renamed"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "forget", "stale-forget-renamed"]
    )
    .contains("forgot"));
    assert!(stale_forget_project.join(".worklane/lane.toml").exists());
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "delete", "smoke"]
    )
    .contains("deleted"));
    assert!(project.exists());
    assert!(!project.join(".worklane/lane.toml").exists());
    assert!(!run(binary, &data, &bin_dir, &["--json", "lane", "list"]).contains("smoke"));
    let defaults_manifest = default_project.join(".worklane/lane.toml");
    let defaults_body = fs::read_to_string(&defaults_manifest).unwrap();
    fs::write(
        &defaults_manifest,
        defaults_body.replacen("name = \"defaults\"", "name = \"defaults-manifest\"", 1),
    )
    .unwrap();
    let dry_reconcile = run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "reconcile", "defaults"],
    );
    assert!(dry_reconcile.contains("index-stale"));
    assert!(dry_reconcile.contains("\"applied\":false"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "reconcile", "defaults", "--apply"],
    )
    .contains("updated registry projection from manifest"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "delete", "defaults-manifest"],
    )
    .contains("deleted"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn drift_protection_requires_an_explicit_override() {
    let root = temp("drift");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    let project = root.join("project");
    fs::create_dir_all(&bin_dir).unwrap();
    fs::create_dir_all(&project).unwrap();
    let podman = bin_dir.join("podman");
    fs::write(
        &podman,
        r#"#!/bin/sh
case "$1:$2" in
  image:exists|rm:-f|run:-d|build:-f) exit 0 ;;
  image:inspect) printf 'sha256:test-image\n'; exit 0 ;;
  inspect:--format)
    case "$3" in
      *Labels*) printf '%s|drift\n' "${4#worklane-drift-}" ;;
      *StartedAt*) printf '2026-08-02 10:00:00 +1000 AEST\n' ;;
      *) printf 'running\n' ;;
    esac
    exit 0
    ;;
  diff:*) printf 'A /etc/worklane-test\n'; exit 0 ;;
  *) exit 0 ;;
esac
"#,
    )
    .unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&podman, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let binary = env!("CARGO_BIN_EXE_worklane");
    let project_arg = project.to_string_lossy().to_string();
    run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "drift",
            "--project",
            &project_arg,
        ],
    );
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "upgrade", "drift"]
    )
    .contains("skipped-drift"));
    assert!(
        run_failure(binary, &data, &bin_dir, &["lane", "delete", "drift"])
            .contains("writable-root drift")
    );
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "forget", "drift"],
    )
    .contains("forgot"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn host_and_image_commands_use_mocked_transports() {
    let root = temp("host-image");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    fs::create_dir_all(&bin_dir).unwrap();
    for (name, body) in [
        ("ssh", "#!/bin/sh\nprintf '[]\\n'\n"),
        ("scp", "#!/bin/sh\nexit 0\n"),
        (
            "podman",
            r#"#!/bin/sh
case "$1:$2" in
  image:exists|build:-f) exit 0 ;;
  image:inspect) printf 'sha256:test-image\n'; exit 0 ;;
  *) exit 0 ;;
esac
"#,
        ),
    ] {
        let path = bin_dir.join(name);
        fs::write(&path, body).unwrap();
        #[cfg(unix)]
        {
            use std::os::unix::fs::PermissionsExt;
            fs::set_permissions(path, fs::Permissions::from_mode(0o755)).unwrap();
        }
    }
    let binary = env!("CARGO_BIN_EXE_worklane");
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "host", "add", "lab", "--ssh", "gerald@lab"]
    )
    .contains("lab"));
    assert!(run(binary, &data, &bin_dir, &["--json", "host", "list"]).contains("gerald@lab"));
    assert!(run(binary, &data, &bin_dir, &["--json", "host", "status"]).contains("reachable"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "host", "bootstrap", "lab"]
    )
    .contains("bootstrapped"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "host", "deploy", "lab", "--binary", binary]
    )
    .contains("activated"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "image",
            "build",
            "--context",
            ".",
            "--tag",
            "localhost/test:latest"
        ]
    )
    .contains("test-image"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "image", "inspect", "localhost/test:latest"]
    )
    .contains("present"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["host", "add", "plain", "--ssh", "plain@lab"]
    )
    .contains("plain@lab"));
    assert!(run_failure(
        binary,
        &data,
        &bin_dir,
        &[
            "host",
            "deploy",
            "lab",
            "--binary",
            binary,
            "--checksum",
            "wrong"
        ]
    )
    .contains("checksum does not match"));
    fs::remove_dir_all(root).unwrap();
}

#[test]
fn remote_controller_relays_json_lifecycle() {
    let root = temp("remote");
    let bin_dir = root.join("bin");
    let data = root.join("data");
    fs::create_dir_all(&bin_dir).unwrap();
    let ssh = bin_dir.join("ssh");
    fs::write(&ssh, r#"#!/bin/sh
payload=$(cat)
case "$*" in
  *"id -un") echo gerald; exit 0;;
esac
request_id=$(printf '%s' "$payload" | sed -n 's/.*"request_id":"\([^"]*\)".*/\1/p')
respond() {
  printf '{"protocol_version":5,"request_id":"%s","success":true,"payload":%s,"error":null}\n' "$request_id" "$1"
}
case "$payload" in
  *"upgrade"*) respond '[]'; exit 0;;
  *"diff"*) respond '{"lane_id":"00000000-0000-4000-8000-000000000005","lane_name":"remote","diff":["C /etc/example"]}'; exit 0;;
esac
respond '{"spec":{"schema_version":5,"id":"00000000-0000-4000-8000-000000000005","name":"remote","container_name":"worklane-remote-00000000-0000-4000-8000-000000000005","session_name":"remote","container_home":"/home/dev","host":"local","project_path":"/tmp/project","profile":{"image":"localhost/test:latest","build_context":"project","containerfile":"Containerfile","embedded_containerfile":true,"network":"outbound","mounts":[],"mount_codex_credentials":true,"mount_gh_credentials":true},"profile_name":"default","created_at":"2026-01-01T00:00:00Z","last_attached":null,"image_digest":null},"state":"running","drift":false,"cached_at":"2026-01-01T00:00:00Z"}'
"#).unwrap();
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        fs::set_permissions(&ssh, fs::Permissions::from_mode(0o755)).unwrap();
    }
    let binary = env!("CARGO_BIN_EXE_worklane");
    run(
        binary,
        &data,
        &bin_dir,
        &["--json", "host", "add", "lab", "--ssh", "gerald@lab"],
    );
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "image",
            "inspect",
            "--host",
            "lab",
            "localhost/test:latest"
        ]
    )
    .contains("\"host\":\"lab\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "image",
            "build",
            "--host",
            "lab",
            "--file",
            "/tmp/Containerfile"
        ]
    )
    .contains("\"host\":\"lab\""));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &[
            "--json",
            "lane",
            "create",
            "remote",
            "--host",
            "lab",
            "--project",
            "/tmp/project",
        ]
    )
    .contains("running"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "diff", "remote"]
    )
    .contains("C /etc/example"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "inspect", "remote"]
    )
    .contains("running"));
    assert!(run(binary, &data, &bin_dir, &["lane", "attach", "remote"]).contains(REMOTE_ID));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["lane", "attach", "remote", "--shell"]
    )
    .contains(REMOTE_ID));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "start", "remote"]
    )
    .contains("running"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "upgrade", "remote", "--force"]
    )
    .contains("[]"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "upgrade", "--all"]
    )
    .contains("[]"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "stop", "remote"]
    )
    .contains("running"));
    assert!(run(
        binary,
        &data,
        &bin_dir,
        &["--json", "lane", "delete", "remote"]
    )
    .contains("deleted"));
    fs::remove_dir_all(root).unwrap();
}
