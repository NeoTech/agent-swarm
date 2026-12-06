//! The usage check of `coor preflight --tool` (NeoTech/agent-swarm#286): run the usage command of the tool, read the used percent and the reset time of each limit, fail closed; format in docs/protocol.md, section 25.

use std::path::Path;
use std::process::Command;
use std::time::Duration;

use jiff::{civil, Timestamp};

use crate::preflight::{Level, Outcome, MAX_RETRY};
use crate::preflight_checks::{run_limited, Check};
use crate::host::{worst_reading, UsageNote};
use crate::preflight_tool::{resolve, Format, Profile, Tool, UsageTable};

/// Runs the usage command: argv and time limit to the output, or a short reason.
pub type Runner<'a> = dyn Fn(&[String], Duration) -> Result<String, String> + 'a;

/// One limit in the usage output.
#[derive(Debug, Clone, PartialEq)]
pub struct Reading {
    pub label: String,
    /// Percent used, 0 to 100.
    pub used: f64,
    pub reset: Option<Timestamp>,
}

/// The file name of a program, for a reason that goes to the broker: a full
/// path can contain a user name and push the end past the length limit (#289).
fn file_name(program: &str) -> &str {
    Path::new(program)
        .file_name()
        .and_then(|name| name.to_str())
        .unwrap_or(program)
}

/// Run the usage command as argv (no shell) in a process group of its own,
/// so that a timeout also stops its child processes. The error is a short reason.
pub fn run_command(argv: &[String], limit: Duration) -> Result<String, String> {
    let Some((program, args)) = argv.split_first() else {
        return Err("no usage command".into());
    };
    let mut command = Command::new(program);
    command.args(args);
    #[cfg(unix)]
    std::os::unix::process::CommandExt::process_group(&mut command, 0);
    let name = file_name(program);
    let ran =
        run_limited(&mut command, limit).map_err(|err| format!("cannot start {name}: {err}"))?;
    match ran.status {
        None => Err(format!("{name} timeout after {} s", limit.as_secs())),
        Some(status) if !status.success() => Err(match status.code() {
            Some(code) => format!("{name} exit {code}"),
            None => format!("{name} stopped by a signal"),
        }),
        Some(_) => Ok(ran.stdout),
    }
}

/// The number before `%` at the end of `text` (`13` in `[███ ] 13`).
fn trailing_number(text: &str) -> Option<f64> {
    let start = text
        .char_indices()
        .rev()
        .take_while(|(_, c)| c.is_ascii_digit() || *c == '.')
        .last()?
        .0;
    text[start..]
        .parse()
        .ok()
        .filter(|n: &f64| (0.0..=100.0).contains(n))
}

/// Read `used-lines`: each line `<label>: <n>% used · resets <time>` whose
/// label starts with one of `limits`. A limit is optional (claude prints no
/// `Current session` line without an active 5-hour window), but each label
/// in `required` must be in the output, a matched line without a used
/// percent is an error, and so is no matched line at all (fail closed).
/// Model lines such as `Current week (Fable)` count too.
pub fn parse_used_lines(
    text: &str,
    limits: &[String],
    required: &[String],
    now: Timestamp,
) -> Result<Vec<Reading>, String> {
    let mut readings = Vec::new();
    for line in text.lines() {
        let Some((label, rest)) = line.trim().split_once(':') else {
            continue;
        };
        let label = label.trim();
        if !limits.iter().any(|limit| label.starts_with(limit.as_str())) {
            continue;
        }
        let (used, after) = rest
            .split_once("% used")
            .and_then(|(number, after)| Some((trailing_number(number.trim_end())?, after)))
            .ok_or_else(|| format!("no used percent for '{label}'"))?;
        let reset = after
            .to_ascii_lowercase()
            .find("resets")
            .and_then(|at| parse_claude_reset(&after[at + "resets".len()..], now));
        readings.push(Reading {
            label: label.to_string(),
            used,
            reset,
        });
    }
    if let Some(missing) = required
        .iter()
        .find(|r| !readings.iter().any(|x| x.label == **r))
    {
        return Err(format!("no match for '{missing}'"));
    }
    if readings.is_empty() {
        let names: Vec<String> = limits.iter().map(|l| format!("'{l}'")).collect();
        return Err(format!("no used percent line for {}", names.join(" or ")));
    }
    Ok(readings)
}

const MONTHS: [&str; 12] = [
    "jan", "feb", "mar", "apr", "may", "jun", "jul", "aug", "sep", "oct", "nov", "dec",
];

/// `3:10pm` or `9am` as (hour 0-23, minute).
fn clock(text: &str) -> Option<(i8, i8)> {
    let text = text.to_ascii_lowercase();
    let (time, pm) = match (text.strip_suffix("am"), text.strip_suffix("pm")) {
        (Some(t), _) => (t.to_string(), false),
        (_, Some(t)) => (t.to_string(), true),
        _ => return None,
    };
    let (hour, minute) = time.split_once(':').unwrap_or((&time, "0"));
    let (hour, minute): (i8, i8) = (hour.parse().ok()?, minute.parse().ok()?);
    if !(1..=12).contains(&hour) || !(0..60).contains(&minute) {
        return None;
    }
    Some((hour % 12 + if pm { 12 } else { 0 }, minute))
}

/// A reset time of `claude -p /usage`: `Dec 3, 3:10pm (America/Los_Angeles)`
/// or `3:10pm (America/Los_Angeles)` (the next such time). The year is not
/// given: a date more than 30 days back is in the next year.
pub fn parse_claude_reset(text: &str, now: Timestamp) -> Option<Timestamp> {
    let (when, zone) = match text.trim().split_once('(') {
        Some((when, zone)) => (when, Some(zone.trim_end().strip_suffix(')')?.trim())),
        None => (text, None),
    };
    let tz = match zone {
        Some(name) => jiff::tz::TimeZone::get(name).ok()?,
        None => jiff::tz::TimeZone::system(),
    };
    let tokens: Vec<String> = when
        .replace(',', " ")
        .split_whitespace()
        .filter(|w| !w.eq_ignore_ascii_case("at"))
        .map(str::to_string)
        .collect();
    let today = now.to_zoned(tz.clone()).date();
    let at = |date: civil::Date, (h, m): (i8, i8)| date.at(h, m, 0, 0).to_zoned(tz.clone()).ok();
    match tokens.as_slice() {
        [time] => {
            let time = clock(time)?;
            let first = at(today, time)?;
            if first.timestamp() >= now {
                Some(first.timestamp())
            } else {
                Some(at(today.tomorrow().ok()?, time)?.timestamp())
            }
        }
        [month, day, time] => {
            let month = month.get(..3)?.to_ascii_lowercase();
            let month = MONTHS.iter().position(|m| *m == month)? as i8 + 1;
            let day: i8 = day.parse().ok()?;
            let time = clock(time)?;
            let this = at(civil::Date::new(today.year(), month, day).ok()?, time)?.timestamp();
            if now.as_second() - this.as_second() > 30 * 86_400 {
                let next = civil::Date::new(today.year() + 1, month, day).ok()?;
                Some(at(next, time)?.timestamp())
            } else {
                Some(this)
            }
        }
        _ => None,
    }
}

/// Read `remaining-tabs` for the chosen pools. Each limit of each pool must
/// be in the output. `disabled` means the limit does not apply; a pool with
/// each limit disabled is an error.
pub fn parse_remaining_tabs(
    text: &str,
    limits: &[String],
    pools: &[String],
) -> Result<Vec<Reading>, String> {
    let mut readings = Vec::new();
    for pool in pools {
        let mut active = 0;
        for limit in limits {
            let fields = text
                .lines()
                .map(|line| line.split('\t').map(str::trim).collect::<Vec<_>>())
                .find(|f| {
                    f.len() >= 3
                        && f[0].eq_ignore_ascii_case(pool)
                        && f[1].eq_ignore_ascii_case(limit)
                })
                .ok_or_else(|| format!("no match for '{pool}' '{limit}'"))?;
            if fields[2].eq_ignore_ascii_case("disabled") {
                continue;
            }
            let remaining = fields[2]
                .strip_suffix('%')
                .and_then(|n| n.trim().parse::<f64>().ok())
                .filter(|n| (0.0..=100.0).contains(n))
                .ok_or_else(|| format!("no percent for '{pool}' '{limit}'"))?;
            active += 1;
            readings.push(Reading {
                label: format!("{pool} {limit}"),
                used: 100.0 - remaining,
                reset: fields.get(3).and_then(|t| t.parse::<Timestamp>().ok()),
            });
        }
        if active == 0 && !limits.is_empty() {
            return Err(format!("each limit of '{pool}' is disabled"));
        }
    }
    Ok(readings)
}

/// The pools to check: the pools of the model. Without a model: the default
/// pool of the profile (agy: `Gemini Models`, the model family of agy when no
/// model is given), or each pool when the profile has no default pool.
pub fn pick_pools(profile: &Profile, model: Option<&str>) -> Result<Vec<String>, String> {
    let Some(model) = model else {
        return Ok(match &profile.default_pool {
            Some(pool) => vec![pool.clone()],
            None => profile.pools.keys().cloned().collect(),
        });
    };
    let model_lower = model.to_ascii_lowercase();
    let chosen: Vec<String> = profile
        .pools
        .iter()
        .filter(|(_, words)| {
            words
                .iter()
                .any(|w| model_lower.contains(&w.to_ascii_lowercase()))
        })
        .map(|(pool, _)| pool.clone())
        .collect();
    if chosen.is_empty() {
        Err(format!("no pool for model {model}"))
    } else {
        Ok(chosen)
    }
}

/// Seconds to the reset, or the profile retry without a reset in the future. At most one day.
fn retry_of(reading: &Reading, profile: &Profile, now: Timestamp) -> u64 {
    let seconds = reading
        .reset
        .map(|reset| reset.as_second() - now.as_second())
        .filter(|s| *s > 0)
        .map_or(profile.retry, |s| s as u64);
    seconds.clamp(1, MAX_RETRY)
}

/// A percent as the output gave it: `95`, or `94.6` (never rounded up to a limit).
fn percent(used: f64) -> String {
    if used.fract() == 0.0 {
        format!("{used:.0}")
    } else {
        format!("{used:.1}")
    }
}

/// Compare the readings with the limits of the profile.
pub fn judge(readings: &[Reading], profile: &Profile, now: Timestamp) -> Check {
    let detail = readings
        .iter()
        .map(|r| format!("{} {}% used", r.label, percent(r.used)))
        .collect::<Vec<_>>()
        .join(", ");
    let waits = readings.iter().filter(|r| r.used >= profile.wait_percent);
    // All the full limits must reset: the latest reset gives the retry.
    if let Some(worst) = waits.max_by_key(|r| retry_of(r, profile, now)) {
        return Check {
            name: "usage".into(),
            outcome: Outcome::wait(
                &format!("usage: {} {}% used", worst.label, percent(worst.used)),
                Some(retry_of(worst, profile, now)),
            ),
            detail,
        };
    }
    let level = if readings.iter().any(|r| r.used >= profile.review_percent) {
        Level::ReviewOnly
    } else {
        Level::Full
    };
    Check {
        name: "usage".into(),
        outcome: Outcome::Ready(level),
        detail,
    }
}

/// The usage check of a profile that is not skipped. Each failure is a WAIT (fail closed).
pub fn usage_check(
    profile: &Profile,
    model: Option<&str>,
    now: Timestamp,
    run: &Runner<'_>,
) -> Check {
    usage_check_readings(profile, model, now, run).0
}

/// [`usage_check`] with the readings it judged (none on a failure).
pub fn usage_check_readings(
    profile: &Profile,
    model: Option<&str>,
    now: Timestamp,
    run: &Runner<'_>,
) -> (Check, Vec<Reading>) {
    let failed = |why: String| Check {
        name: "usage".into(),
        outcome: Outcome::wait(&format!("usage: {why}"), Some(profile.retry)),
        detail: profile.command.join(" "),
    };
    let output = match run(&profile.command, Duration::from_secs(profile.timeout)) {
        Ok(output) => output,
        Err(why) => return (failed(why), Vec::new()),
    };
    let readings = match profile.format {
        Format::UsedLines => parse_used_lines(&output, &profile.limits, &profile.required, now),
        Format::RemainingTabs => pick_pools(profile, model)
            .and_then(|pools| parse_remaining_tabs(&output, &profile.limits, &pools)),
    };
    match readings {
        Ok(readings) if !readings.is_empty() => {
            let mut check = judge(&readings, profile, now);
            if let (Format::RemainingTabs, None, Some(pool)) =
                (profile.format, model, &profile.default_pool)
            {
                check.detail = format!(
                    "{}; default pool {pool}, give --model to pick the pool",
                    check.detail
                );
            }
            (check, readings)
        }
        Ok(_) => (failed("no limit to check".into()), Vec::new()),
        Err(why) => (failed(why), Vec::new()),
    }
}

/// The usage check of the tool (#286). `None`: the tool is not checked.
pub fn tool_usage(
    table: &UsageTable,
    flag: Option<Tool>,
    model: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> Option<Check> {
    tool_usage_note(table, flag, model, env).0
}

/// [`tool_usage`] with the usage note of the resolved tool (#364): `None` when the
/// tool is unclear, not checked, or its usage command failed.
pub fn tool_usage_note(
    table: &UsageTable,
    flag: Option<Tool>,
    model: Option<&str>,
    env: &dyn Fn(&str) -> Option<String>,
) -> (Option<Check>, Option<UsageNote>) {
    let tool = match resolve(flag, table, env) {
        Ok(tool) => tool,
        Err(reason) => {
            let check = Check {
                name: "tool".into(),
                outcome: Outcome::wait(&reason, None),
                detail: reason,
            };
            return (Some(check), None);
        }
    };
    let profile = table.profile(tool);
    if let Some(why) = &profile.skip {
        eprintln!("preflight: usage: not checked ({why})");
        return (None, None);
    }
    let (check, readings) =
        usage_check_readings(&profile, model, jiff::Timestamp::now(), &run_command);
    let note = worst_reading(&readings).map(|worst| UsageNote {
        tool,
        used: worst.used,
        reset: worst.reset,
    });
    (Some(check), note)
}
