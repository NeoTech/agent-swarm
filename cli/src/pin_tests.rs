// Unit tests of the version pin (#532): AGENTS.md permits unwrap, expect and panic in tests.
use super::*;

struct Home(std::path::PathBuf);

impl Home {
    fn new(name: &str, config: &str) -> Home {
        let dir = std::env::temp_dir().join(format!("coor-532-{name}-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&dir);
        std::fs::create_dir_all(&dir).unwrap();
        std::fs::write(dir.join(settings::CONFIG_FILE), config).unwrap();
        Home(dir)
    }
}

impl Drop for Home {
    fn drop(&mut self) {
        let _ = std::fs::remove_dir_all(&self.0);
    }
}

#[test]
fn the_pin_is_a_release_above_the_first_table() {
    for (name, config, want) in [
        ("none", "channel = \"o/r\"\n", None),
        ("plain", "pinned_version = \"0.1.18\"\n", Some("v0.1.18")),
        ("tag", "pinned_version = \"v0.1.18\"\n", Some("v0.1.18")),
    ] {
        let home = Home::new(name, config);
        assert_eq!(read(&home.0).unwrap().as_deref(), want, "{config}");
        assert_eq!(
            header(&home.0).as_deref(),
            want.map(|tag| tag.trim_start_matches('v'))
        );
    }
    for (index, config) in [
        "pinned_version = \"latest\"\n",
        "pinned_version = \"0.1\"\n",
        "pinned_version = \"0.1.18-rc.1\"\n",
        "pinned_version = \"vv0.1.18\"\n",
        "pinned_version = 1\n",
        "[preflight]\npinned_version = \"0.1.18\"\n",
        "[wrap]\npinned_version = \"0.1.18\"\n",
        // A nested table or an array of tables hides the pin too.
        "[preflight.usage.claude]\npinned_version = \"0.1.18\"\n",
        "[[agents]]\nname = \"a\"\n[[agents]]\npinned_version = \"0.1.18\"\n",
        "[a]\nb = [{ pinned_version = \"0.1.18\" }]\n",
        "pinned_version = ",
    ]
    .iter()
    .enumerate()
    {
        let home = Home::new(&format!("bad{index}"), config);
        let err = read(&home.0).unwrap_err();
        assert_eq!(err.exit_code(), 2, "{config}");
        assert_eq!(header(&home.0), None, "{config}");
        assert!(status_line(&home.0).contains("bad pin"), "{config}");
        if config.starts_with('[') {
            assert!(err.to_string().contains("move it above"), "{config}: {err}");
        }
    }
    assert_eq!(read(Path::new("/nonexistent/coor-532")).unwrap(), None);
}

#[test]
fn the_settings_accept_the_key() {
    let home = Home::new(
        "settings",
        "worker_url = \"https://b.example.dev\"\nchannel = \"o/r\"\npinned_version = \"0.1.18\"\n",
    );
    let path = home.0.to_string_lossy().into_owned();
    let env = |key: &str| (key == settings::ENV_HOME).then(|| path.clone());
    settings::load(&settings::Overrides::default(), &env).unwrap();
    assert_eq!(of_env(&env).unwrap().as_deref(), Some("v0.1.18"));
    assert!(status_line(&home.0).contains("pinned at v0.1.18"));
    // No home folder: no pin. A bad COOR_HOME is an error.
    assert_eq!(of_env(&|_| None).unwrap(), None);
    let bad = |key: &str| (key == settings::ENV_HOME).then(|| "~other/coor".to_string());
    assert!(of_env(&bad).is_err());
}

#[test]
fn an_order_installs_up_to_the_pin_and_never_above_it() {
    let install = || Plan::Install("v0.1.20".into());
    let pin = Some("v0.1.18");
    // At the pin: no change, answered done. A retry of an order that installed
    // the pin (its first answer was lost) gives done again, not refused.
    assert_eq!(
        limit("0.1.18", install(), pin),
        (
            Plan::Current("v0.1.18".into()),
            " (pinned; the broker runs v0.1.20)".into()
        )
    );
    // Above the pin already (a shared executable): refused, no downgrade, and
    // the answer names the version of this executable.
    let held = Plan::Refuse(
        "pinned at v0.1.18, but this executable runs v0.1.19; the broker runs v0.1.20".into(),
    );
    assert_eq!(limit("0.1.19", install(), pin), (held, String::new()));
    let (plan, note) = limit("0.1.17", install(), pin);
    assert_eq!(plan, Plan::Install("v0.1.18".into()));
    assert_eq!(note, " (pinned; the broker runs v0.1.20)");
    // Raised to the broker version or above it, or no pin: the order proceeds.
    for pin in [Some("v0.1.20"), Some("v0.2.0"), None] {
        assert_eq!(limit("0.1.18", install(), pin), (install(), String::new()));
    }
    // The broker runs the release of this executable, above the pin: refused too (#549).
    let current = || Plan::Current("v0.1.20".into());
    let held = Plan::Refuse(
        "pinned at v0.1.18, but this executable runs v0.1.20; the broker runs v0.1.20".into(),
    );
    assert_eq!(limit("0.1.20", current(), pin), (held, String::new()));
    for pin in [Some("v0.1.20"), Some("v0.2.0"), None] {
        assert_eq!(limit("0.1.20", current(), pin), (current(), String::new()));
    }
}

/// A broken link can hide a pin: it is an error, not "no pin".
#[cfg(unix)]
#[test]
fn a_broken_config_link_is_an_error() {
    let home = Home::new("link", "");
    let config = home.0.join(settings::CONFIG_FILE);
    let target = home.0.join("shared.toml");
    std::fs::write(&target, "pinned_version = \"0.1.18\"\n").unwrap();
    std::fs::remove_file(&config).unwrap();
    std::os::unix::fs::symlink(&target, &config).unwrap();
    assert_eq!(read(&home.0).unwrap().as_deref(), Some("v0.1.18"));
    std::fs::rename(&target, home.0.join("moved.toml")).unwrap();
    let err = read(&home.0).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(err.to_string().contains("broken link"), "{err}");
    assert!(status_line(&home.0).contains("bad pin"));
    // The settings folder itself can be the broken link.
    let folder = home.0.join("folder");
    std::os::unix::fs::symlink(home.0.join("absent"), &folder).unwrap();
    assert!(read(&folder)
        .unwrap_err()
        .to_string()
        .contains("broken link"));
    // A trailing slash (COOR_HOME=link/) does not hide the broken link.
    assert!(read(&folder.join(""))
        .unwrap_err()
        .to_string()
        .contains("broken link"));
    // A folder with no config.toml still has no pin.
    std::fs::remove_file(&config).unwrap();
    assert_eq!(read(&home.0).unwrap(), None);
}

/// Agents with other pins can share one executable: an update of one agent
/// replaces the release of all. The agent above its pin says so.
#[test]
fn an_executable_above_the_pin_gives_a_warning() {
    let warning = above("0.1.20", Some("v0.1.18")).unwrap();
    assert!(
        warning.contains("v0.1.20, above pinned_version v0.1.18"),
        "{warning}"
    );
    assert!(warning.contains("own executable"), "{warning}");
    let quiet = [
        ("0.1.18", Some("v0.1.18")),
        ("0.1.17", Some("v0.1.18")),
        ("0.1.20", None),
    ];
    for (current, pin) in quiet {
        assert_eq!(above(current, pin), None);
    }
}

#[test]
fn self_update_stops_at_the_pin() {
    let pin = Some("v0.1.18");
    let run = |current: &str, asked, force| choose(current, "v0.1.20".into(), asked, force, pin);
    let Choice::Install { tag, note } = run("0.1.17", false, false).unwrap() else {
        panic!("an older client goes up to the pin");
    };
    assert_eq!(tag, "v0.1.18");
    assert!(note.unwrap().contains("v0.1.20 is not installed"));
    for current in ["0.1.18", "0.1.19"] {
        let held = run(current, false, false).unwrap();
        assert!(matches!(held, Choice::Hold(why) if why.contains("pinned at v0.1.18")));
    }
    // --force with no --to still does not pass the pin, and the pin is never a
    // downgrade: --force only installs the pin again.
    let forced = run("0.1.19", false, true).unwrap();
    assert!(matches!(forced, Choice::Hold(why) if why.contains("own executable")));
    let forced = run("0.1.18", false, true).unwrap();
    assert!(matches!(forced, Choice::Install { tag, .. } if tag == "v0.1.18"));
    let forced = run("0.1.17", false, true).unwrap();
    assert!(matches!(forced, Choice::Install { tag, .. } if tag == "v0.1.18"));
    let err = run("0.1.18", true, false).unwrap_err();
    assert!(err.to_string().contains("raise the pin"), "{err}");
    let forced = run("0.1.18", true, true).unwrap();
    assert!(matches!(forced, Choice::Install { tag, .. } if tag == "v0.1.20"));
    for (tag, pin) in [("v0.1.18", pin), ("v0.1.17", pin), ("v0.1.20", None)] {
        assert_eq!(
            choose("0.1.17", tag.into(), false, false, pin).unwrap(),
            Choice::Install {
                tag: tag.into(),
                note: None
            }
        );
    }
}
