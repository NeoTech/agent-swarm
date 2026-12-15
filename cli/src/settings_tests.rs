// Unit tests: AGENTS.md permits unwrap, expect and panic in tests.
use super::*;
use std::collections::HashMap;

fn temp_home(name: &str) -> PathBuf {
    let dir = std::env::temp_dir().join(format!("coor-settings-{}-{name}", std::process::id()));
    let _ = std::fs::remove_dir_all(&dir);
    std::fs::create_dir_all(&dir).unwrap();
    dir
}

fn env_of(pairs: &[(&str, &str)]) -> impl Fn(&str) -> Option<String> {
    let map: HashMap<String, String> = pairs
        .iter()
        .map(|(k, v)| (k.to_string(), v.to_string()))
        .collect();
    move |key: &str| map.get(key).cloned()
}

const FILE: &str = "worker_url = \"https://file.example.dev\"\nchannel = \"file/repo\"\nagent_id = \"file-agent\"\ngroups = [\"worker\"]\n";

#[test]
fn reads_the_file() {
    let home = temp_home("file");
    std::fs::write(home.join(CONFIG_FILE), FILE).unwrap();
    let env = env_of(&[(ENV_HOME, home.to_str().unwrap())]);
    let s = load(&Overrides::default(), &env).unwrap();
    assert_eq!(s.channel.as_str(), "file/repo");
    assert_eq!(s.agent_id.as_deref(), Some("file-agent"));
    assert_eq!(s.groups, vec!["worker".to_string()]);
    assert_eq!(s.endpoint.host(), "file.example.dev");
}

#[test]
fn environment_overrides_file_and_flag_overrides_environment() {
    let home = temp_home("override");
    std::fs::write(home.join(CONFIG_FILE), FILE).unwrap();
    let env = env_of(&[
        (ENV_HOME, home.to_str().unwrap()),
        (ENV_CHANNEL, "env/repo"),
        (ENV_AGENT_ID, "env-agent"),
        (ENV_WORKER_URL, "https://env.example.dev"),
    ]);
    let s = load(&Overrides::default(), &env).unwrap();
    assert_eq!(s.channel.as_str(), "env/repo");
    assert_eq!(s.agent_id.as_deref(), Some("env-agent"));
    assert_eq!(s.endpoint.host(), "env.example.dev");
    let flags = Overrides {
        channel: Some("flag/repo".into()),
        agent_id: Some("flag-agent".into()),
        worker_url: Some("https://flag.example.dev".into()),
        home: None,
    };
    let s = load(&flags, &env).unwrap();
    assert_eq!(s.channel.as_str(), "flag/repo");
    assert_eq!(s.agent_id.as_deref(), Some("flag-agent"));
    assert_eq!(s.endpoint.host(), "flag.example.dev");
}

#[test]
fn monitor_channel_selection_keeps_writes_single_channel() {
    let home = temp_home("multi");
    std::fs::write(
        home.join(CONFIG_FILE),
        format!("{FILE}channels = [\"one/repo\", \"two/repo\"]\n"),
    )
    .unwrap();
    let flags = Overrides::default();
    let file = env_of(&[(ENV_HOME, home.to_str().unwrap())]);
    let names: Vec<_> = load_monitors(&flags, &[], &file)
        .unwrap()
        .into_iter()
        .map(|settings| settings.channel.as_str().to_owned())
        .collect();
    assert_eq!(names, ["one/repo", "two/repo"]);
    assert_eq!(load(&flags, &file).unwrap().channel.as_str(), "file/repo");
    let env = env_of(&[
        (ENV_HOME, home.to_str().unwrap()),
        (ENV_CHANNEL, "env/repo"),
    ]);
    assert_eq!(
        load_monitors(&flags, &[], &env).unwrap()[0]
            .channel
            .as_str(),
        "env/repo"
    );
    let explicit = load_monitors(&flags, &["flag/repo".into()], &env).unwrap();
    assert_eq!(explicit.len(), 1);
    assert_eq!(explicit[0].channel.as_str(), "flag/repo");
    let duplicate =
        load_monitors(&flags, &["one/repo".into(), "ONE/REPO".into()], &env).unwrap_err();
    assert!(duplicate.to_string().contains("repeated channel"));
    std::fs::remove_dir_all(home).unwrap();
}

#[test]
fn home_comes_from_flag_then_env_then_user_folder() {
    let env = env_of(&[(ENV_HOME, "/env/home"), ("HOME", "/users/a")]);
    let flags = Overrides {
        home: Some("/flag/home".into()),
        ..Overrides::default()
    };
    assert_eq!(home_dir(&flags, &env).unwrap(), PathBuf::from("/flag/home"));
    assert_eq!(
        home_dir(&Overrides::default(), &env).unwrap(),
        PathBuf::from("/env/home")
    );
    let tilde_flag = Overrides {
        home: Some("~/sub".into()),
        ..Overrides::default()
    };
    assert_eq!(
        home_dir(&tilde_flag, &env).unwrap(),
        PathBuf::from("/users/a").join("sub")
    );
    let tilde_env = env_of(&[(ENV_HOME, "~/env-sub"), ("HOME", "/users/a")]);
    assert_eq!(
        home_dir(&Overrides::default(), &tilde_env).unwrap(),
        PathBuf::from("/users/a").join("env-sub")
    );
    let bad_tilde = Overrides {
        home: Some("~bob/x".into()),
        ..Overrides::default()
    };
    assert_eq!(home_dir(&bad_tilde, &env).unwrap_err().exit_code(), 2);
    let env = env_of(&[("HOME", "/users/a")]);
    assert_eq!(
        home_dir(&Overrides::default(), &env).unwrap(),
        PathBuf::from("/users/a").join(".coor")
    );
    let env = env_of(&[("USERPROFILE", "C:\\Users\\a")]);
    assert!(home_dir(&Overrides::default(), &env)
        .unwrap()
        .ends_with(".coor"));
    assert!(home_dir(&Overrides::default(), &env_of(&[])).is_err());
}

#[test]
fn missing_and_bad_values_are_config_errors() {
    let home = temp_home("missing");
    let env = env_of(&[(ENV_HOME, home.to_str().unwrap())]);
    let err = load(&Overrides::default(), &env).unwrap_err();
    assert!(err.to_string().contains("no worker_url"), "{err}");
    std::fs::write(home.join(CONFIG_FILE), "worker_url = \"https://a.dev\"\n").unwrap();
    let err = load(&Overrides::default(), &env).unwrap_err();
    assert!(err.to_string().contains("no channel"), "{err}");
    std::fs::write(home.join(CONFIG_FILE), "worker_url = [1\n").unwrap();
    assert_eq!(
        load(&Overrides::default(), &env).unwrap_err().exit_code(),
        2
    );
    std::fs::write(home.join(CONFIG_FILE), "wrker_url = \"https://a.dev\"\n").unwrap();
    assert!(load(&Overrides::default(), &env).is_err());
    std::fs::write(
        home.join(CONFIG_FILE),
        "worker_url = \"https://a.dev\"\nchannel = \"nochannel\"\n",
    )
    .unwrap();
    assert!(load(&Overrides::default(), &env)
        .unwrap_err()
        .to_string()
        .contains("bad channel"));
    std::fs::write(
        home.join(CONFIG_FILE),
        "worker_url = \"https://a.dev\"\nchannel = \"a/b\"\nagent_id = \"Bad Id\"\n",
    )
    .unwrap();
    assert!(load(&Overrides::default(), &env)
        .unwrap_err()
        .to_string()
        .contains("bad agent_id"));
    // `all` is the address of each agent. It cannot be the id of one.
    let flags = Overrides {
        worker_url: Some("https://a.dev".into()),
        channel: Some("a/b".into()),
        agent_id: Some("all".into()),
        home: None,
    };
    let err = load(&flags, &env_of(&[(ENV_HOME, home.to_str().unwrap())])).unwrap_err();
    assert_eq!(err.exit_code(), 2);
    assert!(
        err.to_string()
            .contains("'all' is the address of each agent"),
        "{err}"
    );
}
