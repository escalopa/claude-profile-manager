//! End-to-end tests: the real `cpm` binary, real processes, a fake Claude.
//!
//! Each test gets its own temp dir with its own copy of the fake Claude
//! binary. cpm matches Claude processes by exact executable path, so tests
//! running in parallel never see each other's instances.

use std::path::{Path, PathBuf};
use std::process::Command as StdCommand;
use std::sync::OnceLock;
use std::time::{Duration, Instant};

use assert_cmd::Command;
use predicates::str::contains;
use serde_json::Value;

fn fake_claude_built() -> &'static Path {
    static PATH: OnceLock<PathBuf> = OnceLock::new();
    PATH.get_or_init(|| {
        let root = Path::new(env!("CARGO_MANIFEST_DIR")).join("../..");
        let out = StdCommand::new(env!("CARGO"))
            .current_dir(&root)
            .args(["build", "-q", "-p", "fake-claude", "--message-format=json"])
            .output()
            .expect("cargo build fake-claude");
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        String::from_utf8_lossy(&out.stdout)
            .lines()
            .filter_map(|l| serde_json::from_str::<Value>(l).ok())
            .filter_map(|v| v["executable"].as_str().map(PathBuf::from))
            .next_back()
            .expect("fake-claude executable path")
    })
}

struct Env {
    dir: tempfile::TempDir,
    fake: PathBuf,
}

impl Env {
    fn new() -> Self {
        let dir = tempfile::tempdir().unwrap();
        let bin = dir.path().join("bin");
        std::fs::create_dir_all(&bin).unwrap();
        let fake = bin.join(format!("claude{}", std::env::consts::EXE_SUFFIX));
        std::fs::copy(fake_claude_built(), &fake).unwrap();
        Self { dir, fake }
    }

    fn app_data(&self) -> PathBuf {
        self.dir.path().join("appdata")
    }

    fn data_dir(&self, slug: &str) -> PathBuf {
        if slug == "default" {
            self.app_data().join("Claude")
        } else {
            self.app_data().join(format!("Claude-{slug}"))
        }
    }

    fn cpm(&self) -> Command {
        let mut c = Command::new(env!("CARGO_BIN_EXE_cpm"));
        c.env("CPM_HOME", self.dir.path().join("home"))
            .env("CPM_APP_DATA_DIR", self.app_data())
            .env("CPM_CLAUDE_PATH", &self.fake)
            .env("FAKE_CLAUDE_MAX_SECS", "90")
            .env_remove("CLAUDE_CONFIG_DIR")
            .timeout(Duration::from_secs(60));
        c
    }

    fn json(&self, args: &[&str]) -> Value {
        let out = self.cpm().args(args).output().unwrap();
        assert!(
            out.status.success(),
            "{}",
            String::from_utf8_lossy(&out.stderr)
        );
        serde_json::from_slice(&out.stdout).unwrap()
    }

    /// The record the fake writes when it starts for a data dir.
    fn record(&self, slug: &str) -> Value {
        let path = self.data_dir(slug).join("fake-launch.json");
        let start = Instant::now();
        loop {
            if let Ok(s) = std::fs::read_to_string(&path) {
                if let Ok(v) = serde_json::from_str(&s) {
                    return v;
                }
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "{slug} never started"
            );
            std::thread::sleep(Duration::from_millis(100));
        }
    }

    fn running(&self) -> Vec<String> {
        let s = self.json(&["status", "--json"]);
        s["instances"]
            .as_array()
            .unwrap()
            .iter()
            .map(|i| match i["owner"]["kind"].as_str().unwrap() {
                "default" => "default".to_string(),
                _ => i["owner"]["value"].as_str().unwrap().to_string(),
            })
            .collect()
    }

    fn wait_running(&self, want: &[&str]) {
        let start = Instant::now();
        loop {
            let mut got = self.running();
            got.sort();
            let mut w: Vec<String> = want.iter().map(|s| s.to_string()).collect();
            w.sort();
            if got == w {
                return;
            }
            assert!(
                start.elapsed() < Duration::from_secs(15),
                "running {got:?}, wanted {w:?}"
            );
            std::thread::sleep(Duration::from_millis(200));
        }
    }

    fn kill_all(&self) {
        let Ok(entries) = std::fs::read_dir(self.app_data()) else {
            return;
        };
        for e in entries.flatten() {
            let rec = e.path().join("fake-launch.json");
            let Ok(s) = std::fs::read_to_string(&rec) else {
                continue;
            };
            let pid = serde_json::from_str::<Value>(&s).unwrap()["pid"]
                .as_u64()
                .unwrap();
            hard_kill(pid);
            let _ = std::fs::remove_file(rec);
        }
    }
}

impl Drop for Env {
    fn drop(&mut self) {
        self.kill_all();
    }
}

fn hard_kill(pid: u64) {
    #[cfg(unix)]
    let _ = StdCommand::new("kill")
        .args(["-9", &pid.to_string()])
        .status();
    #[cfg(windows)]
    let _ = StdCommand::new("taskkill")
        .args(["/F", "/PID", &pid.to_string()])
        .output();
}

#[test]
fn create_list_rename_delete() {
    let env = Env::new();
    env.cpm()
        .args(["create", "Work (Acme)", "--color", "blue"])
        .assert()
        .success()
        .stdout(contains("id: work-acme"));
    env.cpm()
        .args(["create", "work (acme)"])
        .assert()
        .failure()
        .stderr(contains("already exists"));

    let list = env.json(&["list", "--json"]);
    assert_eq!(list.as_array().unwrap().len(), 2);
    assert_eq!(list[1]["target"]["slug"], "work-acme");
    assert!(env.data_dir("work-acme").is_dir());

    env.cpm()
        .args(["rename", "work-acme", "Acme"])
        .assert()
        .success();
    env.cpm()
        .args(["info", "acme"])
        .assert()
        .success()
        .stdout(contains("work-acme"))
        .stdout(contains("Claude-work-acme"));

    env.cpm()
        .args(["note", "acme", "me@acme.com"])
        .assert()
        .success();
    env.cpm()
        .args(["list"])
        .assert()
        .success()
        .stdout(contains("NOTE"))
        .stdout(contains("me@acme.com"));
    env.cpm()
        .args(["note", "acme"])
        .assert()
        .success()
        .stdout(contains("cleared"));

    // No TTY and no --yes: refuse instead of deleting silently.
    env.cpm()
        .args(["delete", "acme"])
        .assert()
        .failure()
        .stderr(contains("--yes"));
    assert!(env.data_dir("work-acme").is_dir());

    env.cpm()
        .args(["delete", "acme", "--purge", "--yes"])
        .assert()
        .success();
    assert!(!env.data_dir("work-acme").exists());
    env.cpm()
        .args(["info", "acme"])
        .assert()
        .failure()
        .stderr(contains("not found"));
}

#[test]
fn default_profile_is_protected() {
    let env = Env::new();
    env.cpm()
        .args(["rename", "default", "x"])
        .assert()
        .failure()
        .stderr(contains("cannot be renamed"));
    env.cpm()
        .args(["delete", "default", "--yes"])
        .assert()
        .failure()
        .stderr(contains("cannot be deleted"));
}

#[test]
fn two_profiles_run_side_by_side_isolated() {
    let env = Env::new();
    env.cpm().args(["create", "Work"]).assert().success();
    env.cpm().args(["create", "Personal"]).assert().success();
    env.cpm()
        .args(["launch", "work", "personal"])
        .assert()
        .success()
        .stdout(contains("Started 'Work'"))
        .stdout(contains("Started 'Personal'"));

    let w = env.record("work");
    let p = env.record("personal");
    assert_ne!(w["pid"], p["pid"]);
    let flag = |v: &Value| {
        v["args"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(|a| a.as_str())
            .find(|a| a.starts_with("--user-data-dir="))
            .map(str::to_string)
    };
    assert_eq!(
        flag(&w),
        Some(format!(
            "--user-data-dir={}",
            env.data_dir("work").display()
        ))
    );
    assert_eq!(
        flag(&p),
        Some(format!(
            "--user-data-dir={}",
            env.data_dir("personal").display()
        ))
    );
    let (wc, pc) = (
        w["claude_config_dir"].as_str().unwrap(),
        p["claude_config_dir"].as_str().unwrap(),
    );
    assert_ne!(wc, pc, "each profile has its own Claude Code dir");
    assert!(wc.ends_with("claude-code"));

    env.wait_running(&["work", "personal"]);
    env.cpm()
        .args(["launch", "work"])
        .assert()
        .success()
        .stdout(contains("already running"));
    std::thread::sleep(Duration::from_millis(500));
    env.wait_running(&["work", "personal"]);

    // Running profiles cannot be deleted.
    env.cpm()
        .args(["delete", "work", "--purge", "--yes"])
        .assert()
        .failure()
        .stderr(contains("is running"));
    assert!(env.data_dir("work").is_dir());

    let list = env.json(&["list", "--json"]);
    let running: Vec<bool> = list
        .as_array()
        .unwrap()
        .iter()
        .map(|v| !v["running"].as_array().unwrap().is_empty())
        .collect();
    assert_eq!(running, [false, true, true]);
}

#[test]
fn launch_default_passes_no_profile_flags() {
    let env = Env::new();
    env.cpm().args(["launch", "default"]).assert().success();
    let r = env.record("default");
    assert_eq!(r["args"].as_array().unwrap().len(), 1, "argv: {r}");
    assert!(r["claude_config_dir"].is_null());
    env.wait_running(&["default"]);
}

#[cfg(unix)] // Windows asks windows to close (WM_CLOSE); the windowless fake has none.
#[test]
fn login_closes_others_detects_sign_in_and_reopens() {
    let env = Env::new();
    env.cpm().args(["create", "Work"]).assert().success();
    env.cpm().args(["create", "Personal"]).assert().success();
    env.cpm()
        .args(["launch", "default", "personal"])
        .assert()
        .success();
    env.wait_running(&["default", "personal"]);
    let before = env.record("personal")["pid"].clone();

    // Plays the user: once the Work window is up, "sign in".
    let work_dir = env.data_dir("work");
    let signer = std::thread::spawn(move || {
        let start = Instant::now();
        while !work_dir.join("fake-launch.json").exists() {
            assert!(start.elapsed() < Duration::from_secs(20));
            std::thread::sleep(Duration::from_millis(100));
        }
        std::thread::sleep(Duration::from_millis(500));
        std::fs::write(
            work_dir.join("config.json"),
            r#"{"lastKnownAccountUuid":"0f0e0d0c-work","oauth:tokenCache":"x"}"#,
        )
        .unwrap();
    });

    env.cpm()
        .args(["login", "work", "--yes", "--timeout", "30"])
        .assert()
        .success()
        .stdout(contains("must close first"))
        .stdout(contains("Signed in (account 0f0e0d0c)"))
        .stdout(contains("Reopened default"))
        .stdout(contains("Reopened Personal"));
    signer.join().unwrap();

    env.wait_running(&["default", "personal", "work"]);
    assert_ne!(
        env.record("personal")["pid"],
        before,
        "personal was restarted"
    );
    let info = env.json(&["info", "work", "--json"]);
    assert_eq!(info["account_id"], "0f0e0d0c-work");
    assert!(info["target"]["signed_in_at"].is_string());
}

#[test]
fn login_times_out_without_sign_in() {
    let env = Env::new();
    env.cpm().args(["create", "Work"]).assert().success();
    env.cpm()
        .args(["login", "work", "--yes", "--timeout", "2"])
        .assert()
        .failure()
        .stderr(contains("not detected"));
    let info = env.json(&["info", "work", "--json"]);
    assert!(info["target"]["signed_in_at"].is_null());
}

#[test]
fn doctor_and_config() {
    let env = Env::new();
    env.cpm().args(["create", "Work"]).assert().success();
    env.cpm()
        .arg("doctor")
        .assert()
        .success()
        .stdout(contains("[ok  ] Claude Desktop found"));

    let missing = env.dir.path().join("nope/claude");
    env.cpm()
        .arg("doctor")
        .env("CPM_CLAUDE_PATH", &missing)
        .assert()
        .failure()
        .stdout(contains("[FAIL]"));

    env.cpm()
        .args(["config", "set", "claude-path", "/x/Claude.app"])
        .assert()
        .success();
    env.cpm()
        .args(["config", "get", "claude-path"])
        .env_remove("CPM_CLAUDE_PATH")
        .assert()
        .success()
        .stdout(contains("/x/Claude.app"));
    env.cpm()
        .args(["config", "set", "colour", "x"])
        .assert()
        .failure()
        .stderr(contains("unsupported config key"));
}

#[test]
fn unknown_profile_is_a_clean_error() {
    let env = Env::new();
    env.cpm()
        .args(["launch", "ghost"])
        .assert()
        .failure()
        .stderr(contains("error: profile 'ghost' not found"));
}

#[test]
fn env_and_run_point_at_the_profile() {
    let env = Env::new();
    env.cpm().args(["create", "Work"]).assert().success();
    let code_dir = env.json(&["info", "work", "--json"])["code_dir"]
        .as_str()
        .unwrap()
        .to_string();
    env.cpm()
        .args(["env", "work", "--shell", "bash"])
        .assert()
        .success()
        .stdout(contains(format!("export CLAUDE_CONFIG_DIR='{code_dir}'")))
        .stdout(contains("export CPM_PROFILE='work'"));
    env.cpm()
        .args(["env", "default", "--shell", "fish"])
        .assert()
        .success()
        .stdout(contains("set -e CLAUDE_CONFIG_DIR"));
    env.cpm()
        .args(["env", "work", "--shell", "tcsh"])
        .assert()
        .failure()
        .stderr(contains("powershell"));

    #[cfg(unix)]
    env.cpm()
        .args([
            "run",
            "work",
            "--",
            "sh",
            "-c",
            r#"echo "dir=$CLAUDE_CONFIG_DIR"; exit 4"#,
        ])
        .assert()
        .code(4)
        .stdout(contains(format!("dir={code_dir}")));
    #[cfg(windows)]
    env.cpm()
        .args([
            "run",
            "work",
            "--",
            "powershell",
            "-NoProfile",
            "-Command",
            "Write-Output ('dir=' + $env:CLAUDE_CONFIG_DIR); exit 4",
        ])
        .assert()
        .code(4)
        .stdout(contains(format!("dir={code_dir}")));
}
