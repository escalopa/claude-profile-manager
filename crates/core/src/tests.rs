//! Behaviour of the operations both front-ends expose, against FakePlatform.

use std::fs;
use std::time::Duration;

use crate::doctor::{self, Level};
use crate::error::Error;
use crate::manager::{Confidence, CreateOptions, LaunchOutcome, Manager};
use crate::model::Target;
use crate::platform::fake::FakePlatform;
use crate::platform::Platform;
use crate::process::{Owner, REOPENED_AFTER_UPDATE};

fn mgr() -> Manager<FakePlatform> {
    Manager::new(FakePlatform::new()).unwrap()
}

fn create(m: &Manager<FakePlatform>, name: &str) -> crate::Profile {
    m.create(name, CreateOptions::default()).unwrap()
}

fn data_dir(m: &Manager<FakePlatform>, ident: &str) -> std::path::PathBuf {
    m.data_dir(&m.resolve(ident).unwrap())
}

fn arg_strings(m: &Manager<FakePlatform>) -> Vec<Vec<String>> {
    m.platform()
        .spawned()
        .iter()
        .map(|c| {
            c.args
                .iter()
                .map(|a| a.to_string_lossy().into_owned())
                .collect()
        })
        .collect()
}

fn write_account(m: &Manager<FakePlatform>, ident: &str, id: &str) {
    let dir = data_dir(m, ident);
    fs::create_dir_all(&dir).unwrap();
    fs::write(
        dir.join("config.json"),
        format!(r#"{{"lastKnownAccountUuid":"{id}"}}"#),
    )
    .unwrap();
}

// ---- create / list ----------------------------------------------------------

#[test]
fn list_starts_with_default() {
    let m = mgr();
    let l = m.list().unwrap();
    assert_eq!(l.len(), 1);
    assert_eq!(l[0].target, Target::Default);
    assert!(l[0].code_dir.is_none());
}

#[test]
fn create_makes_isolated_dirs() {
    let m = mgr();
    let p = create(&m, "Work (Acme)");
    assert_eq!(p.slug, "work-acme");
    let l = m.list().unwrap();
    assert_eq!(l.len(), 2);
    let v = &l[1];
    assert!(v.data_dir.ends_with("Claude-work-acme"));
    assert!(v.data_dir.is_dir());
    let code = v.code_dir.as_ref().unwrap();
    assert!(code.is_dir());
    assert!(
        code.starts_with(m.home()),
        "Code dir lives under the tool's home"
    );
    assert_ne!(v.data_dir, m.default_data_dir());
}

#[test]
fn create_rejects_duplicate_and_reserved_names() {
    let m = mgr();
    create(&m, "Work");
    assert!(matches!(
        m.create("work", Default::default()),
        Err(Error::NameTaken(_))
    ));
    assert!(matches!(
        m.create("Default", Default::default()),
        Err(Error::NameTaken(_))
    ));
    assert!(matches!(
        m.create("   ", Default::default()),
        Err(Error::EmptyName)
    ));
}

#[test]
fn create_never_reuses_a_foreign_folder() {
    let m = mgr();
    // e.g. another app's "Claude-Dev" data next to Claude's.
    let foreign = m.platform().app_data_dir().unwrap().join("Claude-dev");
    fs::create_dir_all(&foreign).unwrap();
    let p = create(&m, "Dev");
    assert_eq!(p.slug, "dev-2");

    let explicit = m.create(
        "Other",
        CreateOptions {
            slug: Some("dev".into()),
            ..Default::default()
        },
    );
    assert!(matches!(explicit, Err(Error::DataDirExists(_))));

    let adopted = m
        .create(
            "Adopted",
            CreateOptions {
                slug: Some("dev".into()),
                adopt: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(adopted.slug, "dev");
}

#[test]
fn adopt_without_an_id_uses_the_names_folder() {
    let m = mgr();
    let foreign = m.platform().app_data_dir().unwrap().join("Claude-dev");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("chat"), "kept").unwrap();
    let p = m
        .create(
            "Dev",
            CreateOptions {
                adopt: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(p.slug, "dev");
    assert_eq!(fs::read_to_string(foreign.join("chat")).unwrap(), "kept");
    // With no folder to adopt it behaves like a plain create.
    let q = m
        .create(
            "Fresh",
            CreateOptions {
                adopt: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert_eq!(q.slug, "fresh");
}

#[test]
fn finds_another_tools_folder_to_adopt() {
    let m = mgr();
    let app_data = m.platform().app_data_dir().unwrap();
    // Made by another tool, spelled its own way, and signed in.
    let foreign = app_data.join("Claude-Dev");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(
        foreign.join("config.json"),
        r#"{"lastKnownAccountUuid":"acct-9"}"#,
    )
    .unwrap();
    let case_insensitive = app_data.join("Claude-dev").is_dir();

    let found = m.existing_folder("Dev", None).unwrap();
    if !case_insensitive {
        // `Claude-dev` is a different, missing folder here.
        assert_eq!(found, None);
        fs::rename(&foreign, app_data.join("Claude-dev")).unwrap();
    }
    let found = m.existing_folder("Dev", None).unwrap().unwrap();
    assert_eq!(found.slug, "dev");
    assert!(found.signed_in);
    if case_insensitive {
        assert_eq!(found.path, foreign);
    }
    // A typed id wins over the name, and unknown or invalid ids find nothing.
    assert_eq!(
        m.existing_folder("Work", Some("dev"))
            .unwrap()
            .unwrap()
            .slug,
        "dev"
    );
    assert_eq!(m.existing_folder("Work", None).unwrap(), None);
    assert_eq!(m.existing_folder("Dev", Some("No Spaces")).unwrap(), None);

    let p = m
        .create(
            "Dev",
            CreateOptions {
                slug: Some(found.slug),
                adopt: true,
                ..Default::default()
            },
        )
        .unwrap();
    assert!(!m.needs_sign_in(&m.resolve(&p.slug).unwrap()));
    // Once a profile uses it, it's no longer offered.
    assert_eq!(m.existing_folder("Dev", None).unwrap(), None);
}

#[test]
fn create_with_non_latin_name_gets_generic_slug() {
    let m = mgr();
    assert_eq!(create(&m, "Работа").slug, "profile");
    assert_eq!(create(&m, "Личное").slug, "profile-2");
    assert_eq!(m.resolve("работа").unwrap().display_name(), "Работа");
}

#[test]
fn create_validates_slug_and_color() {
    let m = mgr();
    let bad = CreateOptions {
        slug: Some("Bad Slug".into()),
        ..Default::default()
    };
    assert!(matches!(m.create("x", bad), Err(Error::InvalidSlug(_))));
    let bad = CreateOptions {
        color: Some("chartreuse".into()),
        ..Default::default()
    };
    assert!(matches!(m.create("x", bad), Err(Error::InvalidColor(_))));
    assert!(
        m.list().unwrap().len() == 1,
        "failed creates leave nothing behind"
    );
}

#[test]
fn copy_mcp_copies_only_mcp_config() {
    let m = mgr();
    let def = m.default_data_dir();
    fs::create_dir_all(&def).unwrap();
    fs::write(
        def.join("claude_desktop_config.json"),
        "{\"mcpServers\":{}}",
    )
    .unwrap();
    fs::write(def.join("Cookies"), "session").unwrap();
    m.create(
        "Work",
        CreateOptions {
            copy_mcp_from: Some("default".into()),
            ..Default::default()
        },
    )
    .unwrap();
    let d = data_dir(&m, "work");
    assert!(d.join("claude_desktop_config.json").is_file());
    assert!(!d.join("Cookies").exists());
}

// ---- rename / delete --------------------------------------------------------

#[test]
fn rename_changes_name_not_paths() {
    let m = mgr();
    create(&m, "Work");
    let before = data_dir(&m, "work");
    let p = m.rename("Work", "Acme Corp").unwrap();
    assert_eq!(p.slug, "work");
    assert_eq!(p.name, "Acme Corp");
    assert_eq!(data_dir(&m, "acme corp"), before);
    assert!(before.is_dir());
}

#[test]
fn rename_guards() {
    let m = mgr();
    create(&m, "A");
    create(&m, "B");
    assert!(matches!(m.rename("a", "b"), Err(Error::NameTaken(_))));
    assert!(matches!(m.rename("a", "default"), Err(Error::NameTaken(_))));
    assert!(matches!(
        m.rename("default", "x"),
        Err(Error::DefaultImmutable(_))
    ));
    assert!(matches!(m.rename("nope", "x"), Err(Error::NotFound(_))));
    // Renaming to a different case of its own name is fine.
    assert_eq!(m.rename("a", "a").unwrap().name, "a");
}

#[test]
fn delete_trashes_everything_and_forgets_profile() {
    let m = mgr();
    create(&m, "Work");
    let d = data_dir(&m, "work");
    let code = m.code_dir(&m.resolve("work").unwrap()).unwrap();
    m.launch("work").unwrap();
    m.platform()
        .procs()
        .iter()
        .for_each(|p| m.platform().kill(p.pid));
    m.delete("work", false).unwrap();
    assert!(!d.exists() && !code.exists());
    let trashed = m.platform().trashed();
    assert!(trashed.contains(&d));
    assert!(matches!(m.resolve("work"), Err(Error::NotFound(_))));
    assert!(
        m.status().unwrap().suspects.is_empty(),
        "launch record removed too"
    );
}

#[test]
fn delete_purge_skips_trash() {
    let m = mgr();
    create(&m, "Work");
    let d = data_dir(&m, "work");
    m.delete("work", true).unwrap();
    assert!(!d.exists());
    assert!(m.platform().trashed().is_empty());
}

#[test]
fn delete_refuses_running_and_default() {
    let m = mgr();
    create(&m, "Work");
    m.launch("work").unwrap();
    assert!(matches!(m.delete("work", false), Err(Error::Running(..))));
    assert!(data_dir(&m, "work").is_dir());
    assert!(matches!(
        m.delete("default", false),
        Err(Error::DefaultImmutable(_))
    ));
}

// ---- launch / processes -----------------------------------------------------

#[test]
fn launch_passes_data_dir_and_code_dir() {
    let m = mgr();
    create(&m, "Work");
    assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Started);
    let cmd = &m.platform().spawned()[0];
    let d = data_dir(&m, "work");
    assert_eq!(
        arg_strings(&m)[0],
        [format!("--user-data-dir={}", d.display())]
    );
    assert_eq!(cmd.env[0].0, "CLAUDE_CONFIG_DIR");
}

#[test]
fn launch_twice_focuses_instead_of_duplicating() {
    // Linux: no way to raise another app's window, so Claude is started again and its
    // single-instance lock hands over to the running one.
    let m = mgr();
    m.platform().set_os(crate::platform::Os::Linux);
    create(&m, "Work");
    m.launch("work").unwrap();
    assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Focused);
    assert_eq!(m.instances().unwrap().len(), 1);
    assert_eq!(m.platform().spawned().len(), 2);
}

#[test]
fn a_running_profile_is_brought_forward_by_its_pid() {
    for os in [crate::platform::Os::Macos, crate::platform::Os::Windows] {
        let m = mgr();
        let fake = m.platform();
        fake.set_os(os);
        fake.set_can_activate(true);
        create(&m, "Work");
        m.launch("work").unwrap();
        let pid = m.instances().unwrap()[0].pid;
        assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Focused);
        assert_eq!(fake.activated(), [pid]);
        // Claude is not started again.
        assert_eq!(fake.spawned().len(), 1, "{os:?}");
    }
}

#[test]
fn mac_never_starts_a_second_copy_when_activation_is_refused() {
    // macOS Claude keeps no lock on its data folder, so a second start would run two
    // copies on one folder. Its own app is opened instead, which only brings it forward.
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Macos);
    let install = fake.install_mac_bundle("1.0");
    create(&m, "Work");
    m.launch("work").unwrap();
    assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Focused);
    let last = fake.spawned().last().unwrap().clone();
    let args: Vec<String> = last
        .args
        .iter()
        .map(|a| a.to_string_lossy().into_owned())
        .collect();
    assert_eq!(args, ["-a".to_string(), install.path.display().to_string()]);
    assert_eq!(m.instances().unwrap().len(), 1);
}

#[test]
fn windows_without_a_window_to_raise_starts_claude_again() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Windows);
    create(&m, "Work");
    m.launch("work").unwrap();
    assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Focused);
    assert_eq!(fake.spawned().len(), 2);
    assert_eq!(fake.activated().len(), 1);
}

#[test]
fn two_profiles_and_default_run_side_by_side() {
    let m = mgr();
    create(&m, "Work");
    create(&m, "Personal");
    m.launch("work").unwrap();
    m.launch("personal").unwrap();
    m.launch("default").unwrap();
    let owners: Vec<Owner> = m
        .instances()
        .unwrap()
        .into_iter()
        .map(|i| i.owner)
        .collect();
    assert_eq!(
        owners,
        [
            Owner::Profile("work".into()),
            Owner::Profile("personal".into()),
            Owner::Default
        ]
    );
    let l = m.list().unwrap();
    assert!(l.iter().all(|v| v.is_running()));
    // Default launch carries no profile flag or env.
    assert!(arg_strings(&m)[2].is_empty());
    assert!(m.platform().spawned()[2].env.is_empty());
}

#[test]
fn classification_ignores_helpers_and_lookalikes() {
    let m = mgr();
    create(&m, "Work");
    let d = data_dir(&m, "work").display().to_string();
    let flag = format!("--user-data-dir={d}");
    m.platform().add_claude(&[&flag]);
    m.platform().add_claude(&["--type=renderer", &flag]);
    m.platform()
        .add_claude(&["--user-data-dir=/somewhere/else"]);
    // Claude Code CLI: a different binary that is also called "claude".
    m.platform()
        .add_process(Some("/usr/local/bin/claude".into()), &["claude"]);
    let owners: Vec<Owner> = m
        .instances()
        .unwrap()
        .into_iter()
        .map(|i| i.owner)
        .collect();
    assert_eq!(
        owners,
        [
            Owner::Profile("work".into()),
            Owner::Unmanaged("/somewhere/else".into())
        ]
    );
}

#[test]
fn explicit_default_dir_counts_as_default() {
    let m = mgr();
    let flag = format!("--user-data-dir={}", m.default_data_dir().display());
    m.platform().add_claude(&[&flag]);
    assert_eq!(m.instances().unwrap()[0].owner, Owner::Default);
}

#[test]
fn missing_claude_is_a_clear_error() {
    let m = mgr();
    m.platform().set_install(None);
    create(&m, "Work");
    assert!(matches!(m.launch("work"), Err(Error::ClaudeNotFound)));
    assert!(m.instances().unwrap().is_empty());
}

#[test]
fn config_claude_path_overrides_detection() {
    let m = mgr();
    let custom = m.platform().root().join("elsewhere/claude");
    m.set_config("claude-path", Some(custom.to_str().unwrap()))
        .unwrap();
    assert_eq!(m.install().unwrap().path, custom);
    m.set_config("claude-path", None).unwrap();
    assert_ne!(m.install().unwrap().path, custom);
    assert!(matches!(
        m.set_config("color", Some("x")),
        Err(Error::UnknownConfigKey(_))
    ));
}

// ---- sign-in -----------------------------------------------------------------

#[test]
fn quit_and_wait_reports_instances_that_refuse() {
    let m = mgr();
    m.launch("default").unwrap();
    let inst = m.instances().unwrap();
    m.platform().make_stubborn(inst[0].pid);
    let stuck = m.quit_and_wait(&inst, Duration::from_secs(2)).unwrap();
    assert_eq!(stuck, inst);
}

// ---- update relaunch -----------------------------------------------------------

#[test]
fn detects_certain_update_relaunch_and_fixes_it() {
    let m = mgr();
    create(&m, "Work");
    m.launch("work").unwrap();
    let pid = m.instances().unwrap()[0].pid;
    // Update: the profile process exits and comes back without its flag.
    m.platform().kill(pid);
    m.platform().advance(3600);
    m.platform().add_claude(&[REOPENED_AFTER_UPDATE]);
    let s = m.status().unwrap();
    assert_eq!(s.suspects.len(), 1);
    assert_eq!(s.suspects[0].slug, "work");
    assert_eq!(s.suspects[0].confidence, Confidence::Certain);

    let fixed = m.fix(false, Duration::from_secs(5)).unwrap();
    assert_eq!(fixed, ["work"]);
    let owners: Vec<Owner> = m
        .instances()
        .unwrap()
        .into_iter()
        .map(|i| i.owner)
        .collect();
    assert_eq!(owners, [Owner::Profile("work".into())]);
    assert!(m.status().unwrap().suspects.is_empty());
}

#[test]
fn timing_only_relaunch_is_possible_and_not_fixed_by_default() {
    let m = mgr();
    create(&m, "Work");
    m.launch("work").unwrap();
    let pid = m.instances().unwrap()[0].pid;
    m.platform().kill(pid);
    m.platform().advance(60);
    m.platform().add_claude(&[]);
    let s = m.status().unwrap();
    assert_eq!(s.suspects[0].confidence, Confidence::Possible);
    assert!(m.fix(false, Duration::from_secs(5)).unwrap().is_empty());
    assert_eq!(m.instances().unwrap()[0].owner, Owner::Default);
}

#[test]
fn default_running_before_launch_is_not_a_suspect() {
    let m = mgr();
    create(&m, "Work");
    m.platform().add_claude(&[]);
    m.platform().advance(10);
    m.launch("work").unwrap();
    let pid = m.instances().unwrap()[1].pid;
    m.platform().kill(pid);
    assert!(m.status().unwrap().suspects.is_empty());
}

// ---- doctor --------------------------------------------------------------------

#[test]
fn doctor_flags_shared_account_and_missing_folder() {
    let m = mgr();
    create(&m, "Work");
    create(&m, "Personal");
    write_account(&m, "work", "same");
    write_account(&m, "default", "same");
    fs::remove_dir_all(data_dir(&m, "personal")).unwrap();
    let checks = doctor::run(&m).unwrap();
    let warn = |needle: &str| {
        checks
            .iter()
            .any(|c| c.level == Level::Warn && c.title.contains(needle))
    };
    assert!(warn("share one account"));
    assert!(warn("no data folder"));
}

#[test]
fn doctor_ok_on_clean_setup() {
    let m = mgr();
    let exe = m.install().unwrap().executable();
    fs::create_dir_all(exe.parent().unwrap()).unwrap();
    fs::write(&exe, "").unwrap();
    create(&m, "Work");
    let checks = doctor::run(&m).unwrap();
    assert!(checks.iter().all(|c| c.level == Level::Ok), "{checks:#?}");
}

#[test]
fn suggest_slug_matches_create() {
    let m = mgr();
    assert_eq!(m.suggest_slug("  ").unwrap(), "");
    assert_eq!(m.suggest_slug("My Work").unwrap(), "my-work");
    create(&m, "My Work");
    // Taken: the suggestion moves on, exactly as create would.
    assert_eq!(m.suggest_slug("my work!").unwrap(), "my-work-2");
    assert_eq!(m.suggest_slug("Работа").unwrap(), "profile");
}

#[test]
fn frame_targets_follow_colour_and_setting() {
    let m = mgr();
    m.create(
        "Work",
        CreateOptions {
            color: Some("yellow".into()),
            ..Default::default()
        },
    )
    .unwrap();
    create(&m, "Plain"); // no colour: never framed
    for p in ["work", "plain", "default"] {
        m.launch(p).unwrap();
    }
    let t = m.frame_targets().unwrap();
    assert_eq!(t.len(), 1);
    assert_eq!(
        (t[0].color.as_str(), t[0].label.as_str()),
        ("d9b023", "Work")
    );

    m.set_config("window-frames", Some("off")).unwrap();
    assert!(m.frame_targets().unwrap().is_empty());
    m.set_config("window-frames", None).unwrap(); // unset = on
    assert_eq!(m.frame_targets().unwrap().len(), 1);
    assert!(matches!(
        m.set_config("window-frames", Some("maybe")),
        Err(Error::InvalidConfigValue { .. })
    ));
}

#[test]
fn note_is_trimmed_cleared_and_limited() {
    let m = mgr();
    create(&m, "Work");
    let p = m.set_note("work", Some("  me@corp.com ")).unwrap();
    assert_eq!(p.note.as_deref(), Some("me@corp.com"));
    // Survives a reload from disk.
    match m.resolve("work").unwrap() {
        Target::Profile(p) => assert_eq!(p.note.as_deref(), Some("me@corp.com")),
        Target::Default => panic!("expected a profile"),
    }
    assert_eq!(m.set_note("work", Some("   ")).unwrap().note, None);
    m.set_note("work", Some("x")).unwrap();
    assert_eq!(m.set_note("work", None).unwrap().note, None);
    let long = "a".repeat(crate::manager::NOTE_MAX + 1);
    assert!(matches!(
        m.set_note("work", Some(&long)),
        Err(Error::NoteTooLong(_))
    ));
    assert!(matches!(
        m.set_note("default", Some("x")),
        Err(Error::DefaultImmutable(_))
    ));
}

#[test]
fn terminal_env_points_at_the_profiles_code_dir() {
    let m = mgr();
    create(&m, "Work");
    let env = m.terminal_env("Work").unwrap();
    let code = m.code_dir(&m.resolve("work").unwrap()).unwrap();
    assert_eq!(env.slug, "work");
    assert!(env.set.contains(&(
        "CLAUDE_CONFIG_DIR".to_string(),
        code.clone().into_os_string()
    )));
    assert!(code.is_dir());
    let d = m.terminal_env("default").unwrap();
    assert_eq!(d.unset, vec!["CLAUDE_CONFIG_DIR"]);
    assert!(m.terminal_env("nope").is_err());
}

#[test]
fn quick_list_orders_and_numbers_profiles() {
    let m = mgr();
    for i in 0..10 {
        create(&m, &format!("P{i}"));
    }
    m.set_color("p0", Some("blue")).unwrap();
    m.set_note("p0", Some("me@corp.com")).unwrap();
    let q = m.quick_list().unwrap();
    assert_eq!(q.len(), 11);
    assert_eq!(q[0].slug, "default");
    assert_eq!(q[0].shortcut, Some(1));
    assert_eq!(q[1].slug, "p0");
    assert_eq!(q[1].color.as_deref(), Some("4a7bd0"));
    assert_eq!(q[1].note.as_deref(), Some("me@corp.com"));
    assert_eq!(q[8].shortcut, Some(9));
    assert_eq!(q[9].shortcut, None);
    assert!(q.iter().all(|i| !i.running));
}

#[test]
fn tray_and_shortcut_settings() {
    let m = mgr();
    let c = m.config().unwrap();
    assert!(c.tray());
    assert!(!c.shortcuts());
    let c = m.set_config("shortcuts", Some("on")).unwrap();
    assert!(c.shortcuts());
    assert_eq!(c.switch("shortcuts"), Some(Some(true)));
    let c = m.set_config("tray", Some("off")).unwrap();
    assert!(!c.tray());
    assert_eq!(
        m.set_config("tray", None).unwrap().switch("tray"),
        Some(None)
    );
    assert_eq!(c.switch("nope"), None);
}

// ---- coloured Dock and taskbar icons -------------------------------------------

fn coloured(m: &Manager<FakePlatform>, name: &str, color: &str) -> crate::Profile {
    m.create(
        name,
        CreateOptions {
            color: Some(color.into()),
            ..Default::default()
        },
    )
    .unwrap()
}

/// The bundle the first launch opened with `open -a`.
fn opened_app(m: &Manager<FakePlatform>) -> std::path::PathBuf {
    let args = arg_strings(m);
    let i = args[0].iter().position(|a| a == "-a").unwrap();
    args[0][i + 1].clone().into()
}

#[test]
fn dock_icons_are_off_by_default() {
    let m = mgr();
    m.platform().set_os(crate::platform::Os::Macos);
    m.platform().install_mac_bundle("1.0");
    coloured(&m, "Work", "blue");
    m.launch("work").unwrap();
    assert!(m.platform().clones().is_empty());
    assert!(crate::paths::same(
        &opened_app(&m),
        &m.platform().detect_claude().unwrap().path
    ));
}

#[test]
fn mac_runs_a_coloured_copy_and_refreshes_it_after_updates() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Macos);
    fake.set_can_activate(true);
    let install = fake.install_mac_bundle("1.0");
    m.set_config("dock-icons", Some("on")).unwrap();
    coloured(&m, "Work", "blue");

    assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Started);
    let dock = m.home().join("profiles/work/dock");
    let app = dock.join("Claude Work.app");
    assert_eq!(fake.clones(), vec![app.clone()]);
    assert_eq!(fake.icons(), vec![(app.clone(), dock.join("icon.png"))]);
    // Launched from the copy, and recognised as the profile.
    assert!(crate::paths::same(&opened_app(&m), &app));
    let inst = m.instances().unwrap();
    assert_eq!(inst[0].owner, Owner::Profile("work".into()));
    assert_eq!(inst[0].app.as_deref(), Some("work"));
    // Can't delete it while its copy runs.
    assert!(matches!(m.delete("work", true), Err(Error::Running(..))));

    // A second launch only brings it forward: no new copy, nothing started.
    let spawned = fake.spawned().len();
    assert_eq!(m.launch("work").unwrap(), LaunchOutcome::Focused);
    assert_eq!(fake.clones().len(), 1);
    assert_eq!(fake.activated(), [inst[0].pid]);
    assert_eq!(fake.spawned().len(), spawned);

    // Quit, nothing changed: reused as is.
    fake.kill(inst[0].pid);
    m.launch("work").unwrap();
    assert_eq!(fake.clones().len(), 1);
    assert_eq!(fake.icons().len(), 1);

    // The copy updated itself (the update wiped the icon): kept, icon set again.
    fake.kill(m.instances().unwrap()[0].pid);
    crate::platform::fake::write_bundle(&app, "1.1");
    m.launch("work").unwrap();
    assert_eq!(fake.clones().len(), 1);
    assert_eq!(fake.icons().len(), 2);

    // Claude itself updated to the same version: still nothing to copy.
    fake.kill(m.instances().unwrap()[0].pid);
    crate::platform::fake::write_bundle(&install.path, "1.1");
    m.launch("work").unwrap();
    assert_eq!(fake.clones().len(), 1);

    // Claude updated past the copy: copied again.
    fake.kill(m.instances().unwrap()[0].pid);
    crate::platform::fake::write_bundle(&install.path, "1.2");
    m.launch("work").unwrap();
    assert_eq!(fake.clones().len(), 2);
    assert_eq!(fake.icons().len(), 3);

    // Rename while stopped: the copy follows the name.
    fake.kill(m.instances().unwrap()[0].pid);
    m.rename("work", "Job").unwrap();
    m.launch("work").unwrap();
    assert!(dock.join("Claude Job.app").exists());
    assert!(!app.exists());
}

#[test]
fn mac_copy_without_its_profile_is_a_certain_relaunch() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Macos);
    fake.install_mac_bundle("1.0");
    m.set_config("dock-icons", Some("on")).unwrap();
    coloured(&m, "Work", "green");
    m.launch("work").unwrap();
    let pid = m.instances().unwrap()[0].pid;
    let exe = m
        .home()
        .join("profiles/work/dock/Claude Work.app/Contents/MacOS/Claude");
    // The update relaunched the copy with no flags: it opened the default data.
    fake.kill(pid);
    let lost = fake.add_process(Some(exe), &["Claude"]);
    let status = m.status().unwrap();
    assert_eq!(status.instances[0].owner, Owner::Default);
    assert_eq!(status.suspects.len(), 1);
    assert_eq!(status.suspects[0].slug, "work");
    assert_eq!(status.suspects[0].default_pid, lost);
    assert_eq!(status.suspects[0].confidence, Confidence::Certain);
}

#[test]
fn copies_are_recognised_whatever_the_case() {
    // Windows normalises paths to lowercase before comparing.
    let m = mgr();
    let dock = m.home().join("profiles").join("work").join("dock");
    let lower = dock
        .join("claude work.app")
        .join("contents")
        .join("macos")
        .join("Claude");
    assert_eq!(m.app_of(&lower).as_deref(), Some("work"));
    let other = dock
        .join("Claude Work.app")
        .join("Contents")
        .join("Resources")
        .join("Claude");
    assert_eq!(m.app_of(&other), None);
}

#[test]
fn turning_dock_icons_off_removes_unused_copies() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Macos);
    fake.install_mac_bundle("1.0");
    m.set_config("dock-icons", Some("on")).unwrap();
    coloured(&m, "Work", "green");
    m.launch("work").unwrap();
    fake.kill(m.instances().unwrap()[0].pid);
    let dock = m.home().join("profiles/work/dock");
    assert!(dock.exists());
    m.set_config("dock-icons", Some("off")).unwrap();
    assert!(!dock.exists());
    // Uncoloured profiles never get one.
    m.set_config("dock-icons", Some("on")).unwrap();
    create(&m, "Plain");
    m.launch("plain").unwrap();
    assert!(!m.home().join("profiles/plain/dock").exists());
}

#[test]
fn linux_gets_a_window_class_and_a_launcher() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Linux);
    m.set_config("dock-icons", Some("on")).unwrap();
    coloured(&m, "Work", "teal");
    let launcher = fake.root().join("applications/cpm-work.desktop");
    // Written as soon as the profile exists, so it shows in the app menu.
    let entry = fs::read_to_string(&launcher).unwrap();
    assert!(entry.contains("StartupWMClass=cpm-work"));
    assert!(entry.contains("--class=cpm-work"));
    assert!(entry.contains("CHROME_DESKTOP=cpm-work.desktop"));
    assert!(m.home().join("profiles/work/dock/icon.png").is_file());

    m.launch("work").unwrap();
    let cmd = &fake.spawned()[0];
    assert!(cmd.args.iter().any(|a| a == "--class=cpm-work"));
    assert!(cmd
        .env
        .iter()
        .any(|(k, v)| k == "CHROME_DESKTOP" && v == "cpm-work.desktop"));

    // Removing the colour, or the profile, removes the launcher.
    fake.kill(m.instances().unwrap()[0].pid);
    m.set_color("work", None).unwrap();
    assert!(!launcher.exists());
    m.set_color("work", Some("teal")).unwrap();
    assert!(launcher.exists());
    m.delete("work", true).unwrap();
    assert!(!launcher.exists());
}

#[test]
fn windows_tags_running_coloured_profiles() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Windows);
    m.set_config("dock-icons", Some("on")).unwrap();
    coloured(&m, "Work", "purple");
    create(&m, "Plain");
    m.launch("work").unwrap();
    m.launch("plain").unwrap();
    m.tag_windows().unwrap();
    let tagged = fake.tagged();
    assert_eq!(tagged.len(), 1);
    assert_eq!(tagged[0].1.app_id, "cpm.work");
    assert_eq!(tagged[0].1.name, "Claude (Work)");
    let ico = fs::read(&tagged[0].1.icon).unwrap();
    assert_eq!(&ico[..4], [0, 0, 1, 0]);
    // No extra arguments on Windows.
    assert_eq!(fake.spawned()[0].args.len(), 1);
}

// ---- launchers ----------------------------------------------------------------

fn launcher_folder(m: &Manager<FakePlatform>) -> std::path::PathBuf {
    m.platform()
        .root()
        .join("applications")
        .join(crate::launchers::FOLDER)
}

#[test]
fn launchers_are_off_by_default() {
    let m = mgr();
    m.platform().set_os(crate::platform::Os::Macos);
    create(&m, "Work");
    assert!(!launcher_folder(&m).exists());
    assert!(m.launchers().unwrap().is_empty());
}

#[test]
fn mac_launchers_follow_the_profiles() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Macos);
    fake.install_mac_bundle("1.0");
    coloured(&m, "Work", "green");
    create(&m, "Plain");
    let folder = launcher_folder(&m);
    // Another tool's app in the same folder, and one with the same name next to it.
    let foreign = folder.join("Claude (Other).app/Contents");
    fs::create_dir_all(&foreign).unwrap();
    fs::write(foreign.join("Info.plist"), "<plist/>").unwrap();

    m.set_config("launchers", Some("on")).unwrap();
    let work = folder.join("Claude (Work).app");
    let script = fs::read_to_string(work.join("Contents/MacOS/launch")).unwrap();
    let cpm = fake.root().join("bin").join("cpm");
    assert!(
        script.ends_with(&format!("exec '{}' launch 'work'\n", cpm.display())),
        "{script}"
    );
    #[cfg(unix)]
    {
        use std::os::unix::fs::PermissionsExt;
        let mode = fs::metadata(work.join("Contents/MacOS/launch"))
            .unwrap()
            .permissions()
            .mode();
        assert_eq!(mode & 0o111, 0o111, "the script must be executable");
    }
    let plist = fs::read_to_string(work.join("Contents/Info.plist")).unwrap();
    assert!(plist.contains("launcher.work</string>"));
    assert!(plist.contains("<string>4caf68</string>"));
    let icns = fs::read(work.join("Contents/Resources/icon.icns")).unwrap();
    assert_eq!(&icns[..4], b"icns");
    assert!(folder.join("Claude (Plain).app").is_dir());
    assert_eq!(m.launchers().unwrap().len(), 2);

    // Renaming moves it, recolouring rewrites it.
    m.rename("work", "Job").unwrap();
    assert!(!work.exists());
    let job = folder.join("Claude (Job).app");
    assert!(job.is_dir());
    m.set_color("work", Some("blue")).unwrap();
    let plist = fs::read_to_string(job.join("Contents/Info.plist")).unwrap();
    assert!(plist.contains("<string>4a7bd0</string>"));

    // Deleting the profile removes its launcher.
    m.delete("work", true).unwrap();
    assert!(!job.exists());

    // Turning them off removes ours only, and keeps the folder for the other app.
    m.set_config("launchers", Some("off")).unwrap();
    assert!(!folder.join("Claude (Plain).app").exists());
    assert!(foreign.is_dir());
    assert!(m.launchers().unwrap().is_empty());
}

#[test]
fn launchers_never_remove_what_they_did_not_write() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Macos);
    create(&m, "Work");
    m.set_config("launchers", Some("on")).unwrap();
    let work = launcher_folder(&m).join("Claude (Work).app");
    // Something else took its place.
    fs::remove_dir_all(&work).unwrap();
    fs::create_dir_all(work.join("Contents")).unwrap();
    fs::write(work.join("Contents/Info.plist"), "<plist/>").unwrap();
    m.set_config("launchers", Some("off")).unwrap();
    assert!(work.join("Contents/Info.plist").is_file());
}

#[test]
fn a_rename_that_only_changes_case_keeps_the_launcher() {
    let m = mgr();
    m.platform().set_os(crate::platform::Os::Macos);
    create(&m, "work");
    m.set_config("launchers", Some("on")).unwrap();
    m.rename("work", "Work").unwrap();
    let folder = launcher_folder(&m);
    let names: Vec<String> = fs::read_dir(&folder)
        .unwrap()
        .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
        .collect();
    assert_eq!(names, ["Claude (Work).app"]);
}

#[test]
fn windows_launchers_are_start_menu_shortcuts() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Windows);
    coloured(&m, "Work", "purple");
    m.set_config("launchers", Some("on")).unwrap();
    let lnk = launcher_folder(&m).join("Claude (Work).lnk");
    let written = fs::read_to_string(&lnk).unwrap();
    let mut lines = written.lines();
    assert_eq!(
        lines.next().unwrap(),
        fake.root().join("bin").join("cpm").display().to_string()
    );
    assert_eq!(lines.next().unwrap(), "launch work");
    let ico = fs::read(lines.next().unwrap()).unwrap();
    assert_eq!(&ico[..4], [0, 0, 1, 0]);
    m.set_config("launchers", Some("off")).unwrap();
    assert!(!lnk.exists());
    assert!(!launcher_folder(&m).exists(), "the empty folder goes too");
}

#[test]
fn linux_launchers_share_the_dock_entry() {
    let m = mgr();
    let fake = m.platform();
    fake.set_os(crate::platform::Os::Linux);
    coloured(&m, "Work", "teal");
    let file = fake.root().join("applications/cpm-work.desktop");
    m.set_config("launchers", Some("on")).unwrap();
    // Paths are quoted differently on the Windows test machine, so only the ends are checked.
    let runs_cpm = |e: &str| e.contains("cpm") && e.contains(" launch work\n");
    let entry = fs::read_to_string(&file).unwrap();
    assert!(runs_cpm(&entry), "{entry}");
    assert!(!entry.contains("StartupWMClass"));
    assert!(m.home().join("profiles/work/launcher/icon.png").is_file());

    // With coloured Dock icons the same file gets the window class and the Dock icon.
    m.set_config("dock-icons", Some("on")).unwrap();
    let entry = fs::read_to_string(&file).unwrap();
    assert!(runs_cpm(&entry), "{entry}");
    assert!(entry.contains("StartupWMClass=cpm-work\n"));
    let dock_icon = m.home().join("profiles/work/dock/icon.png");
    assert!(dock_icon.is_file());

    // Launchers off: Dock icons alone start Claude directly, as before.
    m.set_config("launchers", Some("off")).unwrap();
    let entry = fs::read_to_string(&file).unwrap();
    assert!(entry.contains("--class=cpm-work"));
    m.set_config("dock-icons", Some("off")).unwrap();
    assert!(!file.exists());
}

#[test]
fn doctor_warns_about_a_profile_open_twice() {
    let m = mgr();
    create(&m, "Work");
    let dir = format!("--user-data-dir={}", data_dir(&m, "work").display());
    m.platform().add_claude(&[&dir]);
    m.platform().add_claude(&[&dir]);
    let checks = doctor::run(&m).unwrap();
    let c = checks
        .iter()
        .find(|c| c.title == "Profile 'Work' is open more than once")
        .expect("warned");
    assert_eq!(c.level, Level::Warn);
    assert!(c.detail.starts_with("2 copies"));
}
