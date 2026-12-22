//! Client version marks of issue #275, the same rules as the web console (worker/src/web_console_versions.ts); SemVer 2.0.0 precedence.

/// How far a client version is behind the target.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Tone {
    /// Current, newer, dev or unknown: no update mark.
    None,
    /// An older patch version.
    Amber,
    /// An older major or minor version.
    Red,
}

/// The label and tone of one client version.
#[derive(Debug, Clone, PartialEq, Eq)]
pub struct Mark {
    pub label: String,
    pub tone: Tone,
}

impl Mark {
    pub fn old(&self) -> bool {
        self.tone != Tone::None
    }
}

fn core(version: &str) -> Option<[&str; 3]> {
    let end = version.find(['-', '+']).unwrap_or(version.len());
    let mut parts = version[..end].split('.');
    let mut out = [""; 3];
    for slot in &mut out {
        let part = parts.next()?;
        let number = !part.is_empty()
            && part.bytes().all(|b| b.is_ascii_digit())
            && (part.len() == 1 || !part.starts_with('0'));
        if !number {
            return None;
        }
        *slot = part;
    }
    parts.next().is_none().then_some(out)
}

fn prerelease(version: &str) -> bool {
    version.split('+').next().unwrap_or("").contains('-')
}

/// `X.Y.Z-dev` or `X.Y.Z-dev.<more>`: `-dev` directly after the core, as the web console regex.
fn is_dev(version: &str) -> bool {
    let end = version.find(['-', '+']).unwrap_or(version.len());
    core(version).is_some()
        && version[end..]
            .strip_prefix("-dev")
            .is_some_and(|rest| rest.is_empty() || rest.starts_with('.'))
}

/// A version text that is safe to print: at most 128 bytes of SemVer characters.
pub fn printable(version: &str) -> bool {
    !version.is_empty()
        && version.len() <= 128
        && version
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || b"+-.".contains(&b))
}

/// The mark of `client` against `target`. A missing or prerelease target gives no update mark.
pub fn mark(client: Option<&str>, target: Option<&str>) -> Mark {
    let Some(value) = client.filter(|v| !v.is_empty()) else {
        return Mark {
            label: "unknown".into(),
            tone: Tone::None,
        };
    };
    if is_dev(value) {
        return Mark {
            label: "dev".into(),
            tone: Tone::None,
        };
    }
    let plain = Mark {
        label: format!("v{value}"),
        tone: Tone::None,
    };
    let Some(target) = target.filter(|t| !prerelease(t)) else {
        return plain;
    };
    let (Some(current), Some(latest)) = (core(value), core(target)) else {
        return plain;
    };
    // Numbers without leading zeros: a longer number is larger; equal lengths compare as text.
    let order = current
        .iter()
        .zip(latest)
        .map(|(a, b)| a.len().cmp(&b.len()).then(a.cmp(&b)))
        .find(|o| o.is_ne())
        .unwrap_or_else(|| {
            if prerelease(value) {
                std::cmp::Ordering::Less
            } else {
                std::cmp::Ordering::Equal
            }
        });
    if order.is_ge() {
        return plain;
    }
    let tone = if current[0] != latest[0] || current[1] != latest[1] {
        Tone::Red
    } else {
        Tone::Amber
    };
    // Build metadata does not change the release (SemVer 2.0.0 item 10): the label drops it.
    let release = target.split('+').next().unwrap_or(target);
    Mark {
        label: format!("update: v{value} → v{release}"),
        tone,
    }
}

/// The text for an agent that its `pinned_version` holds back (#532): the pin is older than the
/// target. `None`: no pin, or a pin that lets the update through. The web console has the same rule.
pub fn held(pin: Option<&str>, target: Option<&str>) -> Option<String> {
    let pin = pin.filter(|pin| printable(pin) && !prerelease(pin))?;
    mark(Some(pin), target)
        .old()
        .then(|| format!(" (pinned at v{pin})"))
}

/// The update target in a `/health` or console `broker` object: `latest_release`, else `version`.
pub fn target(broker: &serde_json::Value) -> Option<&str> {
    broker["latest_release"]
        .as_str()
        .or_else(|| broker["version"].as_str())
        .filter(|v| printable(v))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn marks_match_the_web_console() {
        let m = |c: Option<&str>, t: Option<&str>| mark(c, t);
        assert_eq!(m(None, Some("0.2.0")).label, "unknown");
        assert_eq!(m(Some(""), Some("0.2.0")).label, "unknown");
        assert_eq!(m(Some("0.1.0-dev.3+abc1234"), Some("0.2.0")).label, "dev");
        assert_eq!(m(Some("0.1.0-dev"), Some("0.2.0")).label, "dev");
        assert_eq!(
            m(Some("0.2.0"), Some("0.2.0")),
            Mark {
                label: "v0.2.0".into(),
                tone: Tone::None
            }
        );
        assert_eq!(m(Some("0.3.0"), Some("0.2.0")).tone, Tone::None);
        assert_eq!(m(Some("0.10.0"), Some("0.9.0")).tone, Tone::None);
        assert_eq!(
            m(Some("0.2.0"), Some("0.2.1")),
            Mark {
                label: "update: v0.2.0 → v0.2.1".into(),
                tone: Tone::Amber
            }
        );
        assert_eq!(
            m(Some("0.1.0"), Some("0.2.0+abc1234")),
            Mark {
                label: "update: v0.1.0 → v0.2.0".into(),
                tone: Tone::Red
            }
        );
        assert_eq!(m(Some("0.1.9"), Some("0.2.0")).tone, Tone::Red);
        assert_eq!(m(Some("1.2.3"), Some("2.0.0")).tone, Tone::Red);
        assert_eq!(m(Some("0.2.0-rc.1"), Some("0.2.0")).tone, Tone::Amber);
        // A dev or missing target gives no update mark.
        assert_eq!(m(Some("0.1.0"), Some("0.2.0-dev.1+abc")).tone, Tone::None);
        assert_eq!(
            m(Some("0.1.0"), None),
            Mark {
                label: "v0.1.0".into(),
                tone: Tone::None
            }
        );
        assert_eq!(m(Some("junk"), Some("0.2.0")).label, "vjunk");
        assert!(!m(Some("0.1.0-devx"), Some("0.2.0")).label.eq("dev"));
        // `-dev` in the build metadata is not a dev build (the web console regex agrees).
        assert_eq!(m(Some("1.2.3+build-dev"), Some("1.2.4")).tone, Tone::Amber);
        assert_eq!(m(Some("0.1.0-dev+abc"), Some("0.2.0")).tone, Tone::Red);
    }

    #[test]
    fn only_a_pin_below_the_target_holds_an_agent_back() {
        let text = held(Some("0.1.18"), Some("0.1.19+abc")).unwrap();
        assert_eq!(text, " (pinned at v0.1.18)");
        for (pin, target) in [
            (None, Some("0.1.19")),
            (Some("0.1.19"), Some("0.1.19")),
            (Some("0.2.0"), Some("0.1.19")),
            (Some("0.1.18"), None),
            (Some("0.1.18\u{1b}[2J"), Some("0.1.19")),
            (Some("junk"), Some("0.1.19")),
        ] {
            assert_eq!(held(pin, target), None, "{pin:?} {target:?}");
        }
    }

    #[test]
    fn target_prefers_latest_release() {
        let both = serde_json::json!({"version": "0.2.0", "latest_release": "0.1.9"});
        assert_eq!(target(&both), Some("0.1.9"));
        assert_eq!(
            target(&serde_json::json!({"version": "0.2.0"})),
            Some("0.2.0")
        );
        assert_eq!(target(&serde_json::json!({})), None);
        // The target comes from a public route: a control character is refused.
        let bad = serde_json::json!({"version": "0.2.0+\u{1b}[2J"});
        assert_eq!(target(&bad), None);
        assert!(!printable(&"1".repeat(129)));
    }
}
