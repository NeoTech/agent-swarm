//! Tests of the `[wrap]` table of `config.toml` (config.rs, NeoTech/agent-swarm#446, #464, #477, #480); the TOML form is from docs/agent.md.
#![allow(clippy::unwrap_used, clippy::expect_used, clippy::panic)]
use super::*;

fn read(text: &str) -> Result<WrapConfig, String> {
    parse(&toml::from_str::<toml::Table>(text).unwrap())
}

#[test]
fn the_defaults_type_no_direct_message() {
    let config = read("").unwrap();
    assert!(config.direct_from.is_empty() && config.nudge);
    assert_eq!(config.when_busy, WhenBusy::Type);
    assert!(config.profile("claude").unwrap().input_when_busy);
    assert!(config.type_when_busy(config.profile("claude").as_ref()));
    assert!(!config.type_when_busy(None));
    assert_eq!(config.profile("claude").unwrap().prompt, "❯");
    // codex is built in (#521); grok is not.
    assert_eq!(config.profile("codex"), Profile::built_in("codex"));
    assert!(config.profile("grok").is_none());
}

#[test]
fn the_live_codex_profile_of_the_file_is_the_built_in_one() {
    // The hand-written profile of #521 that runs live on codex-cli 0.179.
    let text = "[tool.codex]\nprompt = \"›\"\nframed = true\ndim_is_suggestion = true\ninput_when_busy = true\n";
    let config = read(text).unwrap();
    assert_eq!(
        config.tools,
        Profile::built_in("codex").into_iter().collect::<Vec<_>>()
    );
}

#[test]
fn the_keys_of_the_table() {
    let config = read(
        "direct_from = [\"boss\", \"web-console:ann\"]\nnudge = false\n[tool.codex]\nprompt = \"›\"\ndialog = [\"Allow\"]\n[tool.claude]\nprompt = \">\"\nframed = true\n",
    )
    .unwrap();
    assert_eq!(config.direct_from, ["boss", "web-console-ann"]);
    assert!(!config.nudge);
    assert_eq!(config.profile("codex").unwrap().dialog, ["Allow"]);
    // A profile of the file replaces the built-in one.
    assert_eq!(config.profile("claude").unwrap().prompt, ">");
    assert_eq!(config.profile("claude").unwrap().paste_mark, None);
    let mark = read("[tool.codex]\nprompt = \"›\"\npaste_mark = \"[Pasted \"\n").unwrap();
    let mark = mark.profile("codex").unwrap().paste_mark;
    assert_eq!(mark.as_deref(), Some("[Pasted "));
}

#[test]
fn when_busy_and_a_profile_that_refuses_input_during_a_turn() {
    let hold = read("when_busy = \"hold\"").unwrap();
    assert_eq!(hold.when_busy, WhenBusy::Hold);
    assert!(!hold.type_when_busy(hold.profile("claude").as_ref()));
    let typed = read("when_busy = \"type\"\n[tool.codex]\nprompt = \"›\"\n").unwrap();
    assert!(typed.type_when_busy(typed.profile("codex").as_ref()));
    let refuses = read("[tool.codex]\nprompt = \"›\"\ninput_when_busy = false\n").unwrap();
    let codex = refuses.profile("codex");
    assert!(!codex.as_ref().unwrap().input_when_busy);
    assert!(!refuses.type_when_busy(codex.as_ref()));
}

#[test]
fn quiet_limit_takes_seconds_or_false() {
    // The default types the nudge like a direct line (#477, option 2).
    assert_eq!(read("").unwrap().quiet_limit, Some(Duration::ZERO));
    assert_eq!(
        read("quiet_limit = 0").unwrap().quiet_limit,
        Some(Duration::ZERO)
    );
    let five = read("quiet_limit = 5").unwrap();
    assert_eq!(five.quiet_limit, Some(Duration::from_secs(5)));
    assert_eq!(read("quiet_limit = false").unwrap().quiet_limit, None);
    let day = read(&format!("quiet_limit = {MAX_QUIET_LIMIT_S}")).unwrap();
    assert_eq!(day.quiet_limit, Some(Duration::from_secs(86_400)));
    for bad in [
        "quiet_limit = -1",
        "quiet_limit = 86401",
        "quiet_limit = true",
        "quiet_limit = 1.5",
        "quiet_limit = \"60\"",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

#[test]
fn the_hint_texts_of_a_profile() {
    // The built-in profile knows the hints of the recorded screens.
    let config = read("").unwrap();
    assert_eq!(config.profile("claude").unwrap().hint.len(), 2);
    let config = read("[tool.codex]\nprompt = \"›\"\nhint = [\"Ask *\"]\n").unwrap();
    assert_eq!(config.profile("codex").unwrap().hint, ["Ask *"]);
    // No `hint`: each dim text is text.
    let config = read("[tool.codex]\nprompt = \"›\"\n").unwrap();
    assert!(config.profile("codex").unwrap().hint.is_empty());
    // A hint that matches each dim text is refused (#451).
    for bad in ["\"*\"", "\" * \"", "\"\"", "\"a\\tb\"", "1"] {
        let text = format!("[tool.x]\nprompt = \"a\"\nhint = [{bad}]\n");
        assert!(read(&text).is_err(), "{text}");
    }
}

#[test]
fn the_suggestion_switch_of_a_profile() {
    // #483: built in for claude; a profile of the file sets it or not.
    let config = read("").unwrap();
    assert!(config.profile("claude").unwrap().dim_is_suggestion);
    let config = read("[tool.codex]\nprompt = \"›\"\n").unwrap();
    assert!(!config.profile("codex").unwrap().dim_is_suggestion);
    let config = read("[tool.codex]\nprompt = \"›\"\ndim_is_suggestion = true\n").unwrap();
    assert!(config.profile("codex").unwrap().dim_is_suggestion);
    // A file profile of the same name replaces the built-in one.
    let config = read("[tool.claude]\nprompt = \"❯\"\n").unwrap();
    assert!(!config.profile("claude").unwrap().dim_is_suggestion);
    assert!(read("[tool.x]\nprompt = \"a\"\ndim_is_suggestion = \"yes\"").is_err());
}

#[test]
fn the_paste_switch_of_a_profile() {
    // #585: built in for claude; a profile of the file must set it.
    let paste = |text: &str, tool: &str| read(text).unwrap().profile(tool).unwrap().bracketed_paste;
    assert!(paste("", "claude"));
    assert!(!paste("[tool.claude]\nprompt = \"❯\"\n", "claude"));
    let on = "[tool.codex]\nprompt = \"›\"\nbracketed_paste = true\n";
    assert!(paste(on, "codex"));
    assert!(read("[tool.x]\nprompt = \"a\"\nbracketed_paste = \"yes\"").is_err());
}

#[test]
fn both_console_spellings_give_the_sender_of_the_broker() {
    let config = read("direct_from = [\"web-console-ann\", \"web-console:bob\"]").unwrap();
    assert_eq!(config.direct_from, ["web-console-ann", "web-console-bob"]);
    assert!(read("direct_from = [\"web-console:Bad\"]").is_err());
}

#[test]
fn bad_values_are_refused() {
    for text in [
        "direct_form = [\"boss\"]",
        "direct_from = \"boss\"",
        "direct_from = [\"all\"]",
        "direct_from = [\"Group:x\"]",
        "nudge = 1",
        "when_busy = \"wait\"",
        "when_busy = true",
        "[tool.x]\nprompt = \"a\"\ninput_when_busy = \"no\"",
        "[tool.x]\nprompt = \"a\"\npaste_mark = \" \"",
        "[tool.x]\nprompt = \"a\"\npaste_mark = 1",
        "[tool.x]\nframed = true",
        "[tool.x]\nprompt = \" \"",
        "[tool.x]\nprompt = \"a\"\nkeys = 1",
    ] {
        assert!(read(text).is_err(), "{text}");
    }
}

#[test]
fn deliver_and_channel_wait() {
    // #480: typed input stays the default.
    let config = read("").unwrap();
    assert_eq!(config.deliver, Deliver::Type);
    assert_eq!(config.channel_wait, CHANNEL_WAIT);
    let config = read("deliver = \"channel\"\nchannel_wait = 30").unwrap();
    assert_eq!(config.deliver, Deliver::Channel);
    assert_eq!(config.channel_wait, Duration::from_secs(30));
    assert_eq!(read("deliver = \"type\"").unwrap().deliver, Deliver::Type);
    for bad in [
        "deliver = \"Channel\"",
        "deliver = \"mcp\"",
        "deliver = true",
        "channel_wait = 0",
        "channel_wait = 3601",
        "channel_wait = \"60\"",
        "channel_wait = false",
        "delivery = \"channel\"",
    ] {
        assert!(read(bad).is_err(), "{bad}");
    }
}

#[test]
fn preflight_defaults_to_true_and_takes_a_bool() {
    assert!(read("").unwrap().preflight);
    assert!(!read("preflight = false").unwrap().preflight);
    assert!(read("preflight = true").unwrap().preflight);
    assert!(read("preflight = \"off\"").is_err());
}
