//! The Task Scheduler entry of `coor agent service` on Windows (NeoTech/agent-swarm#676): the XML text that `schtasks /Create /XML` reads; from the public documentation of the Task Scheduler schema and of the command line rules of `CommandLineToArgvW`.

use crate::error::CoorError;

use super::run_args::{SERVICE_LOG, SERVICE_PATH};
use super::service_unit::{comment, xml, Spec};

/// One word of a command line, with the quoting that `CommandLineToArgvW`
/// takes away: a `\` counts as an escape only before a `"`.
fn quote(word: &str) -> String {
    if !word.is_empty() && !word.contains([' ', '\t', '"']) {
        return word.to_string();
    }
    let mut text = String::from("\"");
    let mut slashes = 0;
    for c in word.chars() {
        match c {
            '\\' => slashes += 1,
            '"' => {
                text.push_str(&"\\".repeat(slashes * 2 + 1));
                text.push('"');
                slashes = 0;
            }
            _ => {
                text.push_str(&"\\".repeat(slashes));
                text.push(c);
                slashes = 0;
            }
        }
    }
    text.push_str(&"\\".repeat(slashes * 2));
    text.push('"');
    text
}

/// XML text in ASCII only: `schtasks` reads a file with no byte order mark in
/// the code page of the system, so each other character is a reference. The
/// Task Scheduler replaces `%NAME%` and `$(...)`: these are refused.
fn plain_xml(what: &str, value: &str) -> Result<String, CoorError> {
    if value.contains('%') || value.contains("$(") {
        return Err(CoorError::Config(format!(
            "the {what} {value:?} has a % or a $( that the Task Scheduler replaces: use a folder with a plain path"
        )));
    }
    let mut text = String::new();
    for c in xml(value)?.chars() {
        if c.is_ascii() {
            text.push(c);
        } else {
            text.push_str(&format!("&#{};", u32::from(c)));
        }
    }
    Ok(text)
}

/// The entry: a trigger that repeats each minute starts the loop when it does
/// not run (`IgnoreNew`), also after a failure and at the next login. A login
/// trigger would need administrator rights.
pub(super) fn render(spec: &Spec) -> Result<String, CoorError> {
    let mut words = spec.argv();
    let coor = plain_xml("coor program", &words.remove(0))?;
    words.extend([format!("--{SERVICE_LOG}"), spec.log()]);
    words.extend([format!("--{SERVICE_PATH}"), spec.path.clone()]);
    let words: Vec<String> = words.iter().map(|word| quote(word)).collect();
    let args = plain_xml("command line", &words.join(" "))?;
    let root = plain_xml("agent folder", &spec.root.display().to_string())?;
    let name = plain_xml("name", &spec.name)?;
    let (shown_name, shown_root) = (comment(&name), comment(&root));
    Ok(format!(
        "\
<?xml version=\"1.0\"?>
<!-- Written by `coor agent service install {shown_name}` (NeoTech/agent-swarm#676).
     `coor agent service check {shown_name}` reports a hand edit; install writes this text again.
     A pause without a stop: make the file {shown_root}/STOP (a running session ends normally).
     The trigger starts the loop each minute if it does not run. -->
<Task version=\"1.2\" xmlns=\"http://schemas.microsoft.com/windows/2004/02/mit/task\">
  <RegistrationInfo>
    <Description>coor agent {name}: the loop of coor agent run</Description>
  </RegistrationInfo>
  <Triggers>
    <TimeTrigger>
      <Repetition>
        <Interval>PT1M</Interval>
      </Repetition>
      <StartBoundary>2020-01-01T00:00:00</StartBoundary>
      <Enabled>true</Enabled>
    </TimeTrigger>
  </Triggers>
  <Principals>
    <Principal id=\"Author\">
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>LeastPrivilege</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>IgnoreNew</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowHardTerminate>true</AllowHardTerminate>
    <StartWhenAvailable>true</StartWhenAvailable>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <Hidden>false</Hidden>
    <ExecutionTimeLimit>PT0S</ExecutionTimeLimit>
    <Priority>5</Priority>
  </Settings>
  <Actions Context=\"Author\">
    <Exec>
      <Command>{coor}</Command>
      <Arguments>{args}</Arguments>
      <WorkingDirectory>{root}</WorkingDirectory>
    </Exec>
  </Actions>
</Task>
"
    ))
}

#[cfg(test)]
mod tests {
    use std::path::PathBuf;

    use super::*;

    fn spec(coor: &str, root: &str) -> Spec {
        Spec {
            name: "a--b".into(),
            coor: PathBuf::from(coor),
            agents: PathBuf::from("/x y"),
            root: PathBuf::from(root),
            path: r"C:\my tools\;C:\t".into(),
        }
    }

    #[test]
    fn a_word_keeps_its_value_through_the_command_line_rules() {
        for (word, text) in [
            (r"C:\a\b", r"C:\a\b"),
            ("", "\"\""),
            (r"C:\a b\", r#""C:\a b\\""#),
            (r#"a\"b"#, r#""a\\\"b""#),
            (r"C:\a b\c", r#""C:\a b\c""#),
        ] {
            assert_eq!(quote(word), text, "{word}");
        }
    }

    #[test]
    fn the_entry_is_ascii_xml_with_the_whole_command() {
        let text = render(&spec("/bin/co&or", "/x y/\u{e9}")).unwrap();
        assert!(text.is_ascii(), "{text}");
        for part in [
            "<Command>/bin/co&amp;or</Command>",
            "<Arguments>agent run a--b --agents-dir &quot;/x y&quot; --service-log &quot;",
            r"--service-path &quot;C:\my tools\;C:\t&quot;</Arguments>",
            "<WorkingDirectory>/x y/&#233;</WorkingDirectory>",
            "<LogonType>InteractiveToken</LogonType>",
            "<RunLevel>LeastPrivilege</RunLevel>",
            "<Interval>PT1M</Interval>",
            "<ExecutionTimeLimit>PT0S</ExecutionTimeLimit>",
        ] {
            assert!(text.contains(part), "missing {part} in\n{text}");
        }
        // A login trigger or a high run level needs an administrator.
        assert!(!text.contains("LogonTrigger") && !text.contains("HighestAvailable"));
        let (_, rest) = text.split_once("<!--").unwrap();
        let (note, body) = rest.split_once("-->").unwrap();
        assert!(!note.contains("--"), "{note}");
        assert!(body.trim_start().starts_with("<Task "), "{text}");
    }

    #[test]
    fn a_value_that_the_task_scheduler_replaces_is_refused() {
        for bad in ["/a%TEMP%/coor", "/a$(Arg0)/coor", "/a\nb"] {
            assert!(render(&spec(bad, "/x")).is_err(), "{bad}");
        }
        assert!(render(&spec("/coor", "/x%y")).is_err());
    }
}
