//! `cpm`: run isolated Claude Desktop profiles side by side.
//! All logic lives in `cpm-core`; this file parses arguments and prints results.

use std::io::{self, BufRead, IsTerminal, Write};
use std::process::ExitCode;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::Arc;
use std::time::{Duration, Instant};

use clap::{Parser, Subcommand};
use cpm_core::doctor::{self, Level};
use cpm_core::manager::{Confidence, CreateOptions, LaunchOutcome};
use cpm_core::process::Owner;
use cpm_core::{terminal, Manager, ProfileView, SystemPlatform, Target};

#[derive(Parser)]
#[command(
    name = "cpm",
    version,
    about = "Run several Claude Desktop accounts side by side, each in its own isolated profile",
    after_help = "Profiles are referred to by id (e.g. `work`) or by name (e.g. \"Work (Acme)\"). `default` is your normal Claude install."
)]
struct Cli {
    #[command(subcommand)]
    command: Command,
}

#[derive(Subcommand)]
enum Command {
    /// List profiles and whether they are running
    #[command(visible_alias = "ls")]
    List {
        #[arg(long)]
        json: bool,
    },
    /// Show one profile's details and paths
    Info {
        profile: String,
        #[arg(long)]
        json: bool,
    },
    /// Create a new, empty profile
    Create {
        /// Display name, e.g. "Work"
        name: String,
        /// Fixed id used for folder names (default: derived from the name)
        #[arg(long = "id")]
        slug: Option<String>,
        #[arg(long)]
        color: Option<String>,
        /// Copy the MCP server config (claude_desktop_config.json) from another profile once
        #[arg(long, value_name = "PROFILE")]
        copy_mcp_from: Option<String>,
        /// Use an existing Claude-<id> data folder instead of refusing
        #[arg(long)]
        adopt: bool,
        /// Start sign-in for the new profile right away
        #[arg(long)]
        login: bool,
    },
    /// Change a profile's display name (its data stays where it is)
    #[command(visible_alias = "mv")]
    Rename { profile: String, new_name: String },
    /// Set a profile's color, or `none` to clear it
    Color { profile: String, color: String },
    /// Print shell code that points `claude` (the CLI) at a profile's account.
    /// Use it as: eval "$(cpm env work)"
    Env {
        profile: String,
        /// bash, zsh, fish, powershell or cmd (default: detected from $SHELL)
        #[arg(long)]
        shell: Option<String>,
    },
    /// Open a shell where `claude` (the CLI) uses a profile's account. Type `exit` to leave
    Shell { profile: String },
    /// Run one command with a profile's account, e.g. `cpm run work -- claude`
    Run {
        profile: String,
        #[arg(
            trailing_var_arg = true,
            allow_hyphen_values = true,
            required = true,
            value_name = "COMMAND"
        )]
        command: Vec<std::ffi::OsString>,
    },
    /// Label a profile, e.g. with its account's email. Omit the text to clear it
    Note {
        profile: String,
        text: Option<String>,
    },
    /// Delete a profile; its data goes to the trash unless --purge
    #[command(visible_alias = "rm")]
    Delete {
        profile: String,
        /// Delete permanently instead of moving to the trash
        #[arg(long)]
        purge: bool,
        /// Do not ask for confirmation
        #[arg(short, long)]
        yes: bool,
    },
    /// Start one or more profiles (or bring them to the front)
    #[command(visible_alias = "open")]
    Launch {
        #[arg(required = true)]
        profiles: Vec<String>,
    },
    /// Sign a profile in safely: closes other Claude windows so the sign-in link reaches this one
    Login {
        profile: String,
        /// Quit other Claude windows without asking
        #[arg(short, long)]
        yes: bool,
        /// Seconds to wait for sign-in to finish
        #[arg(long, default_value_t = 600)]
        timeout: u64,
    },
    /// Show running Claude instances and problems that need attention
    Status {
        #[arg(long)]
        json: bool,
    },
    /// Restore profiles that an auto-update relaunched as the default profile
    Fix {
        /// Also fix timing-based ("possible") cases
        #[arg(long)]
        include_possible: bool,
    },
    /// Check the setup and report problems
    Doctor {
        #[arg(long)]
        json: bool,
    },
    /// Read or change settings (keys: claude-path, window-frames, tray, shortcuts, dock-icons, launchers)
    Config {
        #[command(subcommand)]
        action: ConfigAction,
    },
}

#[derive(Subcommand)]
enum ConfigAction {
    Get { key: Option<String> },
    Set { key: String, value: String },
    Unset { key: String },
}

type M = Manager<SystemPlatform>;
type Res = Result<ExitCode, Box<dyn std::error::Error>>;

fn main() -> ExitCode {
    let cli = Cli::parse();
    match cpm_core::system()
        .map_err(Into::into)
        .and_then(|m| run(&m, cli.command))
    {
        Ok(code) => code,
        Err(e) => {
            eprintln!("error: {e}");
            ExitCode::FAILURE
        }
    }
}

fn run(m: &M, cmd: Command) -> Res {
    match cmd {
        Command::List { json } => list(m, json),
        Command::Info { profile, json } => info(m, &profile, json),
        Command::Create {
            name,
            slug,
            color,
            copy_mcp_from,
            adopt,
            login: then_login,
        } => {
            let p = m.create(
                &name,
                CreateOptions {
                    slug,
                    color,
                    copy_mcp_from,
                    adopt,
                },
            )?;
            println!("Created profile '{}' (id: {}).", p.name, p.slug);
            if then_login {
                login(m, &p.slug, false, 600)
            } else {
                println!("Next: `cpm login {}` to sign it in.", p.slug);
                Ok(ExitCode::SUCCESS)
            }
        }
        Command::Rename { profile, new_name } => {
            let p = m.rename(&profile, &new_name)?;
            println!("Renamed to '{}' (id {} unchanged).", p.name, p.slug);
            Ok(ExitCode::SUCCESS)
        }
        Command::Env { profile, shell } => {
            let shell = match shell {
                Some(s) => s.parse()?,
                None => terminal::Shell::detect(std::env::var_os("SHELL").as_deref()),
            };
            print!("{}", m.terminal_env(&profile)?.render(shell));
            Ok(ExitCode::SUCCESS)
        }
        Command::Shell { profile } => {
            let env = m.terminal_env(&profile)?;
            let shell = terminal::interactive_shell(std::env::var_os("SHELL"));
            eprintln!(
                "Opening a shell where `claude` uses the '{}' profile. Type `exit` to leave.",
                env.slug
            );
            let code = terminal::run(&env, &shell, &[])?;
            eprintln!("Left the '{}' profile shell.", env.slug);
            Ok(exit_code(code))
        }
        Command::Run { profile, command } => {
            let env = m.terminal_env(&profile)?;
            let (program, args) = command.split_first().expect("clap requires a command");
            Ok(exit_code(terminal::run(&env, program, args)?))
        }
        Command::Note { profile, text } => {
            let p = m.set_note(&profile, text.as_deref())?;
            match p.note {
                Some(n) => println!("'{}' note: {n}", p.name),
                None => println!("'{}' note cleared.", p.name),
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Color { profile, color } => {
            let c = (!color.eq_ignore_ascii_case("none")).then_some(color.as_str());
            let p = m.set_color(&profile, c)?;
            println!(
                "'{}' color: {}.",
                p.name,
                p.color.as_deref().unwrap_or("none")
            );
            Ok(ExitCode::SUCCESS)
        }
        Command::Delete {
            profile,
            purge,
            yes,
        } => delete(m, &profile, purge, yes),
        Command::Launch { profiles } => launch(m, &profiles),
        Command::Login {
            profile,
            yes,
            timeout,
        } => login(m, &profile, yes, timeout),
        Command::Status { json } => status(m, json),
        Command::Fix { include_possible } => {
            let fixed = m.fix(include_possible, Duration::from_secs(30))?;
            if fixed.is_empty() {
                println!("Nothing to fix.");
            } else {
                println!("Relaunched as their own profiles: {}.", fixed.join(", "));
            }
            Ok(ExitCode::SUCCESS)
        }
        Command::Doctor { json } => doctor_cmd(m, json),
        Command::Config { action } => config(m, action),
    }
}

// ---- output helpers -----------------------------------------------------------

fn print_json(v: &impl serde::Serialize) -> Result<(), Box<dyn std::error::Error>> {
    println!("{}", serde_json::to_string_pretty(v)?);
    Ok(())
}

fn short(id: &str) -> &str {
    &id[..id.len().min(8)]
}

fn running_label(v: &ProfileView) -> String {
    match v.running.as_slice() {
        [] => "stopped".into(),
        [i] => format!("running (pid {})", i.pid),
        many => format!("running ({} processes)", many.len()),
    }
}

fn owner_label(m: &M, o: &Owner) -> String {
    match o {
        Owner::Default => "default".into(),
        Owner::Profile(s) => m
            .resolve(s)
            .map(|t| format!("{} ({s})", t.display_name()))
            .unwrap_or_else(|_| s.clone()),
        Owner::Unmanaged(d) => format!("unmanaged: {}", d.display()),
    }
}

// ---- commands -------------------------------------------------------------------

fn list(m: &M, json: bool) -> Res {
    let views = m.list()?;
    if json {
        print_json(&views)?;
        return Ok(ExitCode::SUCCESS);
    }
    let rows: Vec<[String; 5]> = views
        .iter()
        .map(|v| {
            [
                v.slug().to_string(),
                v.target.display_name().to_string(),
                running_label(v),
                v.account_id
                    .as_deref()
                    .map(|a| short(a).to_string())
                    .unwrap_or_else(|| "-".into()),
                match &v.target {
                    Target::Profile(p) => p.note.clone().unwrap_or_default(),
                    Target::Default => String::new(),
                },
            ]
        })
        .collect();
    let header = ["ID", "NAME", "STATUS", "ACCOUNT", "NOTE"].map(String::from);
    let mut w = [0usize; 5];
    for r in std::iter::once(&header).chain(&rows) {
        for (i, c) in r.iter().enumerate() {
            w[i] = w[i].max(c.chars().count());
        }
    }
    for r in std::iter::once(&header).chain(&rows) {
        let line: Vec<String> = r
            .iter()
            .enumerate()
            .map(|(i, c)| format!("{c:<width$}", width = w[i]))
            .collect();
        println!("{}", line.join("  ").trim_end());
    }
    Ok(ExitCode::SUCCESS)
}

fn info(m: &M, ident: &str, json: bool) -> Res {
    let v = m.get(ident)?;
    if json {
        print_json(&v)?;
        return Ok(ExitCode::SUCCESS);
    }
    println!("Name:     {}", v.target.display_name());
    println!("Id:       {}", v.slug());
    if let Target::Profile(p) = &v.target {
        if let Some(c) = &p.color {
            println!("Color:    {c}");
        }
        if let Some(n) = &p.note {
            println!("Note:     {n}");
        }
        println!("Created:  {}", p.created_at.format("%Y-%m-%d %H:%M UTC"));
    }
    println!("Status:   {}", running_label(&v));
    println!(
        "Account:  {}",
        v.account_id.as_deref().unwrap_or("not signed in")
    );
    println!("Data:     {}", v.data_dir.display());
    match &v.code_dir {
        Some(c) => println!("Code:     {}", c.display()),
        None => println!("Code:     ~/.claude (shared with your terminal `claude`)"),
    }
    Ok(ExitCode::SUCCESS)
}

fn confirm(question: &str, assume_yes: bool) -> Result<bool, Box<dyn std::error::Error>> {
    if assume_yes {
        return Ok(true);
    }
    if !io::stdin().is_terminal() {
        return Err("confirmation needed, re-run with --yes".into());
    }
    print!("{question} [y/N] ");
    io::stdout().flush()?;
    let mut line = String::new();
    io::stdin().lock().read_line(&mut line)?;
    Ok(matches!(line.trim().to_lowercase().as_str(), "y" | "yes"))
}

fn delete(m: &M, ident: &str, purge: bool, yes: bool) -> Res {
    let v = m.get(ident)?;
    let what = if purge {
        "PERMANENTLY delete"
    } else {
        "move to the trash"
    };
    println!("Profile '{}' ({}):", v.target.display_name(), v.slug());
    println!("  data: {}", v.data_dir.display());
    if let Some(c) = &v.code_dir {
        println!("  code: {}", c.display());
    }
    if !confirm(
        &format!("This will {what} its local data, sign-in and settings. Continue?"),
        yes,
    )? {
        println!("Cancelled.");
        return Ok(ExitCode::FAILURE);
    }
    let p = m.delete(ident, purge)?;
    println!(
        "Deleted '{}'{}.",
        p.name,
        if purge { "" } else { " (data is in the trash)" }
    );
    Ok(ExitCode::SUCCESS)
}

fn launch(m: &M, idents: &[String]) -> Res {
    // Resolve everything first so a typo doesn't leave a half-started set.
    let targets: Vec<Target> = idents
        .iter()
        .map(|i| m.resolve(i))
        .collect::<Result<_, _>>()?;
    for t in &targets {
        let others_running = m
            .instances()?
            .iter()
            .any(|i| !matches!(&i.owner, Owner::Profile(s) if s == t.slug()));
        let outcome = m.launch_target(t)?;
        match outcome {
            LaunchOutcome::Started => println!("Started '{}'.", t.display_name()),
            LaunchOutcome::Focused => println!(
                "'{}' is already running, brought it to the front.",
                t.display_name()
            ),
        }
        if outcome == LaunchOutcome::Started && m.needs_sign_in(t) && others_running {
            eprintln!(
                "note: '{}' is not signed in yet and other Claude windows are open. The sign-in link may land in one of them. Use `cpm login {}` instead.",
                t.display_name(),
                t.slug()
            );
        }
    }
    Ok(ExitCode::SUCCESS)
}

fn login(m: &M, ident: &str, yes: bool, timeout: u64) -> Res {
    let (target, others) = m.sign_in_blockers(ident)?;
    let name = target.display_name().to_string();

    if !others.is_empty() {
        println!(
            "The sign-in link is delivered to only one running Claude, so these must close first:"
        );
        for i in &others {
            println!("  - {} (pid {})", owner_label(m, &i.owner), i.pid);
        }
        if !confirm("Quit them now? They are reopened after sign-in.", yes)? {
            println!("Cancelled.");
            return Ok(ExitCode::FAILURE);
        }
    }
    let session = m
        .begin_sign_in(target.slug(), Duration::from_secs(30))
        .map_err(|e| match e {
            cpm_core::Error::Running(who, pid) => format!(
                "Claude window '{who}' (pid {pid}) did not quit. Quit it manually and run `cpm login {}` again",
                target.slug()
            )
            .into(),
            other => Box::<dyn std::error::Error>::from(other),
        })?;

    let interactive = io::stdin().is_terminal();
    println!(
        "Sign in to '{name}' in the Claude window that just opened.{}",
        if interactive {
            " Waiting… (press Enter if you are done and it isn't detected)"
        } else {
            " Waiting…"
        }
    );
    let confirmed = Arc::new(AtomicBool::new(false));
    if interactive {
        let flag = confirmed.clone();
        std::thread::spawn(move || {
            let mut line = String::new();
            if matches!(io::stdin().lock().read_line(&mut line), Ok(n) if n > 0) {
                flag.store(true, Ordering::SeqCst);
            }
        });
    }
    let deadline = Instant::now() + Duration::from_secs(timeout);
    while m.poll_sign_in(&session).is_none()
        && !confirmed.load(Ordering::SeqCst)
        && Instant::now() < deadline
    {
        std::thread::sleep(Duration::from_millis(500));
    }

    let out = m.finish_sign_in(session, confirmed.load(Ordering::SeqCst))?;
    match (&out.account_id, out.signed_in) {
        (Some(acct), _) => println!("Signed in (account {}).", short(acct)),
        (None, true) => println!("Marked as signed in (confirmed by you)."),
        (None, false) => eprintln!("Sign-in was not detected within {timeout}s."),
    }
    for o in &out.reopened {
        println!("Reopened {}.", owner_label(m, o));
    }
    for (o, e) in &out.reopen_errors {
        eprintln!("warning: could not reopen {}: {e}", owner_label(m, o));
    }
    if !out.same_account_as.is_empty() {
        eprintln!(
            "warning: '{name}' uses the same account as {}. If that's not intended, sign out there.",
            out.same_account_as.join(", ")
        );
    }
    Ok(if out.signed_in {
        ExitCode::SUCCESS
    } else {
        ExitCode::FAILURE
    })
}

fn status(m: &M, json: bool) -> Res {
    let s = m.status()?;
    if json {
        print_json(&s)?;
        return Ok(ExitCode::SUCCESS);
    }
    match &s.install {
        Some(i) => println!("Claude: {}", i.path.display()),
        None => println!("Claude: not found (set it with `cpm config set claude-path <path>`)"),
    }
    if s.instances.is_empty() {
        println!("No Claude instances running.");
    } else {
        println!("Running:");
        for i in &s.instances {
            println!(
                "  pid {:<7} {}{}",
                i.pid,
                owner_label(m, &i.owner),
                if i.reopened_after_update {
                    "  [reopened after update]"
                } else {
                    ""
                }
            );
        }
    }
    for x in &s.suspects {
        let how = match x.confidence {
            Confidence::Certain => "was relaunched by an update as the default profile",
            Confidence::Possible => "may have been relaunched by an update as the default profile",
        };
        println!(
            "! '{}' {how} (pid {}). Run `cpm fix`{}.",
            x.slug,
            x.default_pid,
            if x.confidence == Confidence::Possible {
                " --include-possible"
            } else {
                ""
            }
        );
    }
    Ok(ExitCode::SUCCESS)
}

fn doctor_cmd(m: &M, json: bool) -> Res {
    let checks = doctor::run(m)?;
    let failed = checks.iter().any(|c| c.level == Level::Fail);
    if json {
        print_json(&checks)?;
    } else {
        for c in &checks {
            let tag = match c.level {
                Level::Ok => "ok  ",
                Level::Warn => "warn",
                Level::Fail => "FAIL",
            };
            println!("[{tag}] {}: {}", c.title, c.detail);
        }
    }
    Ok(if failed {
        ExitCode::FAILURE
    } else {
        ExitCode::SUCCESS
    })
}

fn config(m: &M, action: ConfigAction) -> Res {
    match action {
        ConfigAction::Get { key } => {
            let cfg = m.config()?;
            let all = key.is_none();
            match key.as_deref() {
                None | Some("claude-path") => {}
                Some(k) if cfg.switch(k).is_some() => {}
                Some(k) => return Err(cpm_core::Error::UnknownConfigKey(k.into()).into()),
            }
            if all || key.as_deref() == Some("claude-path") {
                let detected = m.install().map(|i| i.path.display().to_string());
                println!(
                    "claude-path = {}",
                    cfg.claude_path
                        .as_ref()
                        .map(|p| p.display().to_string())
                        .unwrap_or_else(|| format!(
                            "(auto: {})",
                            detected.unwrap_or_else(|| "not found".into())
                        ))
                );
            }
            for (k, default) in cpm_core::model::SWITCHES {
                if all || key.as_deref() == Some(k) {
                    let stored = cfg.switch(k).flatten();
                    let on = stored.unwrap_or(default);
                    let src = if stored.is_some() { "" } else { " (default)" };
                    println!("{k} = {}{src}", if on { "on" } else { "off" });
                }
            }
        }
        ConfigAction::Set { key, value } => {
            m.set_config(&key, Some(&value))?;
            println!("{key} = {value}");
            if key == "launchers" {
                print_launchers(m)?;
            }
        }
        ConfigAction::Unset { key } => {
            m.set_config(&key, None)?;
            println!("{key} unset (back to the default).");
            if key == "launchers" {
                print_launchers(m)?;
            }
        }
    }
    Ok(ExitCode::SUCCESS)
}

/// Shows where the launchers are, and any error writing them (setting the config hides it).
fn print_launchers(m: &M) -> Result<(), Box<dyn std::error::Error>> {
    m.refresh_launchers()?;
    let list = m.launchers()?;
    if list.is_empty() {
        println!("No launchers.");
    }
    for l in list {
        println!("{}: {}", l.slug, l.path.display());
    }
    Ok(())
}

/// Passes a child's exit code on, clamped to what a process can return.
fn exit_code(code: i32) -> ExitCode {
    ExitCode::from(u8::try_from(code).unwrap_or(1))
}
