//! Stands in for Claude Desktop in `cpm` integration tests.
//!
//! - Data dir: `--user-data-dir=<dir>`, else `$CPM_APP_DATA_DIR/Claude` (the default profile).
//! - Single instance per data dir, like Electron: a second start exits at once.
//! - Writes `<dir>/fake-launch.json` with its pid, argv and `CLAUDE_CONFIG_DIR`.
//! - Then idles until it is terminated.

use std::fs::{self, OpenOptions};
use std::path::PathBuf;
use std::time::Duration;

fn main() {
    let args: Vec<String> = std::env::args().collect();
    let dir = args
        .iter()
        .find_map(|a| a.strip_prefix("--user-data-dir=").map(PathBuf::from))
        .or_else(|| std::env::var_os("CPM_APP_DATA_DIR").map(|d| PathBuf::from(d).join("Claude")))
        .expect("no data dir");
    fs::create_dir_all(&dir).expect("create data dir");

    let lock = OpenOptions::new()
        .create(true)
        .truncate(false)
        .write(true)
        .open(dir.join("fake.lock"))
        .expect("open lock");
    if lock.try_lock().is_err() {
        // Another instance owns this data dir: "forward" and exit, as Claude does.
        return;
    }

    let record = format!(
        "{{\"pid\":{},\"args\":{},\"claude_config_dir\":{}}}\n",
        std::process::id(),
        json_list(&args),
        std::env::var("CLAUDE_CONFIG_DIR")
            .map(|v| json_str(&v))
            .unwrap_or_else(|_| "null".into()),
    );
    fs::write(dir.join("fake-launch.json"), record).expect("write record");

    // Safety net: never outlive a test run by much.
    let max = std::env::var("FAKE_CLAUDE_MAX_SECS")
        .ok()
        .and_then(|s| s.parse().ok())
        .unwrap_or(120);
    std::thread::sleep(Duration::from_secs(max));
    drop(lock);
}

fn json_str(s: &str) -> String {
    let mut out = String::from("\"");
    for c in s.chars() {
        match c {
            '"' => out.push_str("\\\""),
            '\\' => out.push_str("\\\\"),
            c if (c as u32) < 0x20 => out.push_str(&format!("\\u{:04x}", c as u32)),
            c => out.push(c),
        }
    }
    out.push('"');
    out
}

fn json_list(items: &[String]) -> String {
    let parts: Vec<String> = items.iter().map(|s| json_str(s)).collect();
    format!("[{}]", parts.join(","))
}
