//! Optional human console using the Ratatui and Crossterm public APIs; broker contract in docs/console.md.
use crate::{credentials, error::CoorError, http, inbox, send, settings};
use crossterm::event::{self, Event, KeyEventKind};
use ratatui::backend::Backend;
use serde_json::Value;
use std::io::{IsTerminal, Write};
use std::sync::mpsc::{self, Receiver, Sender};
use std::time::{Duration, Instant};
mod actions;
mod arrange;
mod audit;
mod bell;
mod churn;
mod colour;
#[cfg(test)]
mod colour_tests;
mod cursor;
#[cfg(test)]
mod cursor_tests;
mod detail;
#[cfg(test)]
mod detail_tests;
mod detail_text;
mod doing;
mod ended;
mod extras;
mod feed;
mod find;
mod fleet;
#[cfg(test)]
mod fleet_filter_tests;
mod fleet_order;
mod github;
mod help;
mod host_view;
mod input;
#[cfg(test)]
mod key_table_tests;
mod keys;
#[cfg(test)]
mod keys_tests;
mod layout;
#[cfg(test)]
mod layout_tests;
mod live;
#[cfg(test)]
mod modal_tests;
mod model;
mod pane;
#[cfg(test)]
mod parity_tests;
mod pr_lease;
mod preflight_view;
mod quit;
mod recipient;
mod renewal;
mod send_modal;
mod status;
mod status_line;
mod term;
mod threads;
mod traffic;
mod version_view;
mod view;
#[cfg(test)]
mod web_parity_tests;
use model::Model;

/// The snapshot poll; the web console polls at the same rate.
const POLL: Duration = Duration::from_secs(5);
/// The health poll and the wait after a failed snapshot.
const HEALTH_POLL: Duration = Duration::from_secs(30);

enum Request {
    Send(send::SendOptions),
    Audit(String),
    Stop,
}
enum Update {
    Snapshot(Value),
    Health(Value),
    HealthFailed(CoorError),
    Sent(Result<(), CoorError>),
    Audit(Result<audit::Page, CoorError>),
    Github(u64, github::Fetch),
    Failed(CoorError),
}

fn worker(
    settings: settings::Settings,
    mut token: credentials::Token,
    live: renewal::Live,
    requests: Receiver<Request>,
    updates: Sender<Update>,
) {
    let mut client = http::Client::new(&settings.endpoint, &settings.channel, &token);
    let mut renewal = renewal::Renewal::default();
    let mut after = 0;
    let mut next = Instant::now();
    let mut next_health = Instant::now();
    loop {
        if Instant::now() >= next {
            match client.get_json(&format!("console?after={after}")) {
                Ok(snapshot) => {
                    if let Some(seq) = snapshot["messages"]
                        .as_array()
                        .and_then(|m| m.last())
                        .and_then(|m| m["seq"].as_u64())
                    {
                        after = seq;
                    }
                    let backlog = snapshot["last_seq"].as_u64().is_some_and(|seq| seq > after);
                    if updates.send(Update::Snapshot(snapshot)).is_err() {
                        return;
                    }
                    next = Instant::now()
                        + if backlog {
                            Duration::from_millis(250)
                        } else {
                            // Issue #238: a short poll, so a stream that opens or closes shows in seconds.
                            POLL
                        };
                }
                Err(err) => {
                    // #382: a new console token in the credentials file keeps the console open.
                    if let Some(fresh) = renewal.next(&settings, &token, &err) {
                        *live.lock().unwrap_or_else(|e| e.into_inner()) = fresh.clone();
                        token = fresh;
                        client = http::Client::new(&settings.endpoint, &settings.channel, &token);
                        next = Instant::now();
                        continue;
                    }
                    // A suspended session (#303) is not ended: the poll goes on and a good check resumes it.
                    let ended = ended::ends_session(&err);
                    let err = renewal::scrubbed(err, &token);
                    if updates.send(Update::Failed(err)).is_err() || ended {
                        return;
                    }
                    next = Instant::now() + HEALTH_POLL;
                }
            }
        }
        if Instant::now() >= next_health {
            next_health = Instant::now() + HEALTH_POLL;
            match http::health(&settings.endpoint) {
                Ok(health) => {
                    if updates.send(Update::Health(health)).is_err() {
                        return;
                    }
                }
                Err(err) => {
                    if updates.send(Update::HealthFailed(err)).is_err() {
                        return;
                    }
                }
            }
        }
        match requests.recv_timeout(Duration::from_millis(100)) {
            Ok(Request::Stop) | Err(mpsc::RecvTimeoutError::Disconnected) => return,
            Ok(Request::Send(options)) => {
                // #382: the send goes again with a new console token, one time for each ended token.
                let result = renewal::send_renewing(
                    &settings,
                    &mut token,
                    &live,
                    &mut renewal,
                    &options,
                    |token, options| send::run(&settings, token, options, &mut std::io::sink()),
                );
                client = http::Client::new(&settings.endpoint, &settings.channel, &token);
                let result = result.map_err(|err| renewal::scrubbed(err, &token));
                if updates.send(Update::Sent(result)).is_err() {
                    return;
                }
                next = Instant::now();
            }
            Ok(Request::Audit(route)) => {
                // A 401 or 403 here ends only the Audit view; the feed decides if the session ended.
                let result = client
                    .get_json(&route)
                    .and_then(|answer| audit::rows(&answer, &token));
                if updates.send(Update::Audit(result)).is_err() {
                    return;
                }
            }
            Err(mpsc::RecvTimeoutError::Timeout) => {}
        }
    }
}

/// Issue #263: the GitHub reader of the Doing line. It reads without a credential,
/// one number at a time, and stops the batch at a rate limit answer.
fn github_reader(repo: String, requests: Receiver<Vec<u64>>, updates: Sender<Update>) {
    let agent = github::agent();
    for batch in requests {
        let mut paused = None;
        for number in batch {
            let fetch = match paused {
                Some(wait) => github::Fetch::Paused(wait),
                None => github::fetch(&agent, github::API, &repo, number)
                    .unwrap_or(github::Fetch::Data(None)),
            };
            if let github::Fetch::Paused(wait) = fetch {
                paused = Some(wait);
            }
            if updates.send(Update::Github(number, fetch)).is_err() {
                return;
            }
        }
    }
}

/// The sequences that Ratatui does not draw: a copy (OSC 52) and the links (OSC 8).
fn after_draw(
    terminal: &mut ratatui::DefaultTerminal,
    model: &mut Model,
    linked: &mut (ratatui::layout::Size, Vec<term::Spot>),
    stale: &[term::Stale],
) -> std::io::Result<()> {
    if let Some(sequence) = model.clipboard.take() {
        let mut out = std::io::stdout();
        out.write_all(sequence.as_bytes())?;
        out.flush()?;
    }
    if !model.terminal_copies {
        return Ok(());
    }
    if !stale.is_empty() {
        // Ratatui writes only the cells that changed, so the others keep their old link.
        let cells = stale.iter().map(|(x, y, cell)| (*x, *y, cell));
        terminal.backend_mut().draw(cells)?;
        Backend::flush(terminal.backend_mut())?;
    }
    // A write at each draw would clear a mouse selection of the link.
    let now = (terminal.size()?, model.links.borrow().clone());
    if *linked != now {
        term::link(&mut std::io::stdout(), &now.1)?;
        *linked = now;
    }
    Ok(())
}

struct Restore;
impl Drop for Restore {
    fn drop(&mut self) {
        ratatui::restore();
    }
}
fn io_error(_: std::io::Error) -> CoorError {
    CoorError::Io("console terminal I/O failed".into())
}

pub fn run(args: &[String], env: &dyn Fn(&str) -> Option<String>) -> Result<(), CoorError> {
    let Some(flags) = inbox::options(args, "console")? else {
        println!("Usage: coor console [settings]\nSign in first: coor login --console\nOne channel per session. The session has no fixed expiry: it ends when an admin\nrevokes it, or after 30 days with no request. The broker suspends it while\nGitHub does not confirm admin or maintain permission (or push for a login on\nthe console allow-list of the channel). The console then shows the reason and\nwhat to do, and the session resumes after the next good check.\n");
        return Ok(());
    };
    let settings = settings::load(&flags, env)?;
    let token = credentials::load_console(&settings.home, &settings.channel)?;
    if !std::io::stdin().is_terminal() || !std::io::stdout().is_terminal() {
        return Err(CoorError::Usage(
            "console needs an interactive terminal".into(),
        ));
    }
    let no_draft = ended::Draft {
        target: String::new(),
        body: String::new(),
        nonce: None,
    };
    // Check access before changing terminal modes.
    let first = http::Client::new(&settings.endpoint, &settings.channel, &token)
        .get_json("console?after=0")
        .map_err(|err| ended::session_ended(err, &settings, &token, &no_draft))?;
    let mut model = Model::new(settings.channel.as_str());
    model.health = http::health(&settings.endpoint)?;
    model.snapshot(first)?;
    model.colour = colour::enabled(env);
    model.terminal_copies = term::capable(env);
    // Issue #299: the feed marks the messages of this agent id as sent.
    model.identify(
        http::Client::new(&settings.endpoint, &settings.channel, &token).get_json("identity"),
    );
    model.restore_filters(&settings.home)?;
    let filter_home = settings.home.clone();
    let end_settings = settings.clone();
    let live: renewal::Live = std::sync::Arc::new(std::sync::Mutex::new(token.clone()));
    let end_live = live.clone();
    let mut terminal = ratatui::try_init().map_err(io_error)?;
    let restore = Restore;
    let (requests, receive) = mpsc::channel();
    let (updates, incoming) = mpsc::channel();
    let (github_requests, github_receive) = mpsc::channel();
    let (repo, github_updates) = (settings.channel.as_str().to_owned(), updates.clone());
    std::thread::spawn(move || github_reader(repo, github_receive, github_updates));
    // A blocked request cannot block input or terminal cleanup. HTTP has a 30 s deadline.
    std::thread::spawn(move || worker(settings, token, live, receive, updates));
    let result = event_loop(
        &mut terminal,
        &mut model,
        &requests,
        &github_requests,
        &incoming,
        &|draft| ended::keep_note(&end_settings, &renewal::live_token(&end_live), draft),
    );
    let _ = requests.send(Request::Stop);
    // The note of a kept draft must be on the normal screen.
    drop(restore);
    if let Ok(Some(note)) = &result {
        eprintln!("coor: {note}");
    }
    model.save_filters(&filter_home)?;
    // A session that the broker ended says why and keeps the unsent draft (#154).
    result.map(drop).map_err(|err| {
        ended::session_ended(
            err,
            &end_settings,
            &renewal::live_token(&end_live),
            &model.draft(),
        )
    })
}

fn event_loop(
    terminal: &mut ratatui::DefaultTerminal,
    model: &mut Model,
    requests: &Sender<Request>,
    github: &Sender<Vec<u64>>,
    updates: &Receiver<Update>,
    keep: quit::Keep,
) -> Result<Option<String>, CoorError> {
    // The links on the screen now; they are written again only when they change.
    let mut linked: (ratatui::layout::Size, Vec<term::Spot>) = Default::default();
    loop {
        for update in updates.try_iter() {
            match update {
                Update::Snapshot(snapshot) => model.snapshot(snapshot)?,
                Update::Health(health) => model.health_read(Ok(health)),
                Update::HealthFailed(err) => model.health_read(Err(err)),
                Update::Sent(Err(err)) if ended::ends_session(&err) => return Err(err),
                Update::Sent(result) => model.sent(result),
                Update::Audit(result) => model.audit.loaded(result),
                Update::Github(number, fetch) => model.github_loaded(number, fetch, Instant::now()),
                Update::Failed(err) => {
                    if ended::ends_session(&err) {
                        return Err(err);
                    }
                    model.feed_failed(&err);
                }
            }
        }
        let wanted = model.github_wanted(Instant::now());
        // The Doing line is optional: a stopped reader leaves `issue?` and keeps the console.
        if !wanted.is_empty() && github.send(wanted).is_err() {
            model.warn("GitHub reader stopped; Doing shows issue?.".into());
        }
        if let Some(route) = model.audit_due(Instant::now()) {
            requests
                .send(Request::Audit(route))
                .map_err(|_| CoorError::Transport("console session ended; sign in again".into()))?;
        }
        model.expire(Instant::now());
        let mut stale = Vec::new();
        terminal
            .draw(|frame| {
                view::draw(frame, model);
                stale = term::stale(&linked.1, &model.links.borrow(), frame.buffer_mut());
            })
            .map_err(io_error)?;
        after_draw(terminal, model, &mut linked, &stale).map_err(io_error)?;
        if !event::poll(Duration::from_millis(100)).map_err(io_error)? {
            continue;
        }
        let Event::Key(key) = event::read().map_err(io_error)? else {
            continue;
        };
        if key.kind != KeyEventKind::Press {
            continue;
        }
        match quit::on_key(model, key, keep)? {
            quit::Flow::Quit(note) => return Ok(note),
            quit::Flow::Continue(Some(options)) => requests
                .send(Request::Send(options))
                .map_err(|_| CoorError::Transport("console session ended; sign in again".into()))?,
            quit::Flow::Continue(None) => {}
        }
    }
}
