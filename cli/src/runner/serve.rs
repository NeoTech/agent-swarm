//! The work of the creating agent: make a JIT config for each request, seal it for the host, delete old runners on GitHub and publish the inventory (docs/decisions/304-runner-enrolment.md, sections 13.2 and 13.12; NeoTech/agent-swarm#304).

use std::collections::BTreeSet;
use std::io::Write;

use serde_json::{json, Value};

use super::broker::{self, Broker, Entry, Request, Work};
use super::checks::{self, Problem};
use super::github::{GitHub, Runner, Scope};
use super::seal::{self, Purpose, SecretKey};
use super::store::Store;
use super::{label_work, SELF_HOSTED};
use crate::channel::Channel;
use crate::error::CoorError;

/// A started runner that is not in the list of GitHub for this time finished its one job.
const GONE_MS: u64 = 2 * 60 * 1000;
/// A started runner that never connected is lost after this time.
const LOST_MS: u64 = 15 * 60 * 1000;
const INVENTORY_MS: u64 = 60 * 1000;
/// The broker takes 200 runners in one inventory.
const MAX_INVENTORY: usize = 200;
/// The broker takes 48 KiB in one request.
const MAX_INVENTORY_BYTES: usize = 40 * 1024;
/// The largest JIT config. The sealed text also has the events (16 KiB in all).
const MAX_CONFIG: usize = 15 * 1024;

/// The creating agent of one channel.
pub(super) struct Maker<'a> {
    pub broker: &'a dyn Broker,
    pub github: GitHub<'a>,
    pub channel: &'a Channel,
    pub store: &'a Store,
    pub key: SecretKey,
}

/// What one pass keeps for the next one.
#[derive(Default)]
pub(super) struct Memory {
    /// The broker time of the last inventory.
    published_ms: Option<u64>,
    /// The problems of the last pass with work: each one is printed one time, until it goes.
    told: BTreeSet<String>,
    /// The problems of this pass.
    now: BTreeSet<String>,
}

impl Memory {
    fn tell(&mut self, diag: &mut dyn Write, text: String) {
        if self.now.insert(text.clone()) && !self.told.contains(&text) {
            say(diag, &text);
        }
    }
}

/// A refusal of GitHub, or of one list by the broker, is a line for the operator. Another error ends the pass.
fn go_on(
    result: Result<(), CoorError>,
    memory: &mut Memory,
    diag: &mut dyn Write,
) -> Result<(), CoorError> {
    match result {
        Err(
            err @ (CoorError::Config(_)
            | CoorError::Refused {
                status: 400 | 413, ..
            }),
        ) => {
            memory.tell(diag, err.to_string());
            Ok(())
        }
        other => other,
    }
}

/// One line for the operator. It never has a secret. A closed stderr does not stop the work.
pub(super) fn say(diag: &mut dyn Write, text: &str) {
    let _ = writeln!(diag, "coor runner: {}", crate::error::one_line(text));
}

impl Maker<'_> {
    fn settle(&self, id: &str, outcome: &str, clean: bool, code: &str) -> Result<(), CoorError> {
        let order =
            json!({"op": "settle", "id": id, "outcome": outcome, "clean": clean, "code": code});
        match self.broker.call(order) {
            // The broker deleted an old row.
            Err(CoorError::Refused { status: 404, .. }) => Ok(()),
            other => other.map(|_| ()),
        }
    }

    /// Do all the work that waits now.
    pub(super) fn pass(&self, memory: &mut Memory, diag: &mut dyn Write) -> Result<(), CoorError> {
        let work = broker::work(self.broker)?;
        let due = memory
            .published_ms
            .is_none_or(|last| work.now_ms.saturating_sub(last) >= INVENTORY_MS);
        let idle = work.requests.is_empty()
            && work.started.is_empty()
            && work.ended.is_empty()
            && work.label_changes.is_empty();
        if idle && !due {
            return Ok(());
        }
        let result = self.work(&work, due, memory, diag);
        let now = std::mem::take(&mut memory.now);
        match &result {
            Ok(()) => memory.told = now,
            // A pass that stopped early did not see each problem again.
            Err(_) => memory.told.extend(now),
        }
        result
    }

    fn work(
        &self,
        work: &Work,
        due: bool,
        memory: &mut Memory,
        diag: &mut dyn Write,
    ) -> Result<(), CoorError> {
        let site = match checks::site(&self.github, self.channel, &work.settings) {
            Ok(site) => site,
            Err(Problem::Later(failure)) => return Err(failure.into()),
            Err(Problem::Refuse { code, text }) => {
                memory.tell(diag, text);
                for request in &work.requests {
                    self.settle(&request.id, "failed", true, code)?;
                }
                for order in &work.label_changes {
                    label_work::done(self.broker, &order.id, Err(code))?;
                }
                return Ok(());
            }
        };
        if !work.requests.is_empty() {
            self.requests(work, &site, diag)?;
        }
        let runners = match self.github.runners(&site.scope) {
            Ok(runners) => runners,
            Err(failure) if failure.is_transient() => return Err(failure.into()),
            Err(failure) => {
                memory.tell(diag, CoorError::from(failure).to_string());
                return Ok(());
            }
        };
        // One runner that GitHub does not delete must not stop the work for the others.
        for entry in &work.ended {
            go_on(
                self.clean_up(entry, &site.scope, &runners, diag),
                memory,
                diag,
            )?;
        }
        for entry in &work.started {
            go_on(
                self.watch(entry, &site.scope, &runners, work.now_ms),
                memory,
                diag,
            )?;
        }
        for order in &work.label_changes {
            label_work::change(
                self.broker,
                &self.github,
                &site.scope,
                &runners,
                order,
                diag,
            )?;
        }
        if due || !work.label_changes.is_empty() || !work.requests.is_empty() {
            go_on(self.publish(&site.scope), memory, diag)?;
            memory.published_ms = Some(work.now_ms);
        }
        Ok(())
    }

    fn requests(
        &self,
        work: &Work,
        site: &checks::Site,
        diag: &mut dyn Write,
    ) -> Result<(), CoorError> {
        match checks::fork_controls(&self.github, site, &work.settings) {
            Ok(()) => {}
            Err(Problem::Later(failure)) => return Err(failure.into()),
            Err(Problem::Refuse { code, text }) => {
                say(diag, &text);
                for request in &work.requests {
                    self.settle(&request.id, "failed", true, code)?;
                }
                return Ok(());
            }
        }
        let pins = self.store.pins()?;
        for request in &work.requests {
            // The broker gives the public key. Only the pin, which a person checked, makes it good (C5).
            let print = seal::fingerprint(&request.public_key);
            let problem = match (pins.hosts.get(&request.host), print) {
                (None, _) => Some("not_pinned"),
                (Some(pin), Some(print)) if *pin == print => None,
                _ => Some("pin_mismatch"),
            };
            if let Some(code) = problem {
                say(
                    diag,
                    &format!("no runner for {}: {code}; compare its fingerprint on the host and run coor runner pin", request.host),
                );
                self.settle(&request.id, "failed", true, code)?;
                continue;
            }
            self.make(request, work, &site.scope, diag)?;
        }
        Ok(())
    }

    /// Make one runner on GitHub and store its sealed config.
    fn make(
        &self,
        request: &Request,
        work: &Work,
        scope: &Scope,
        diag: &mut dyn Write,
    ) -> Result<(), CoorError> {
        let mut labels = vec![SELF_HOSTED.to_string()];
        labels.extend(request.labels.iter().cloned());
        let (runner_id, config) = match self.github.new_runner(scope, &request.name, &labels) {
            Ok(made) => made,
            // GitHub can have the runner. The next pass then gets a conflict and cleans it up.
            Err(failure) if failure.is_transient() => return Err(failure.into()),
            Err(failure) => {
                // A conflict: an earlier call made this random name, so the clean-up deletes it.
                let clean = failure.status != 409;
                let code = failure.code();
                say(diag, &CoorError::from(failure).to_string());
                return self.settle(&request.id, "failed", clean, code);
            }
        };
        let stored = self.seal_and_put(request, work, runner_id, &config);
        let Err(err) = stored else {
            say(
                diag,
                &format!("runner {} made for {}", request.name, request.host),
            );
            return Ok(());
        };
        // Nobody gets this config, so its runner must not stay.
        let gone = self.github.delete(scope, runner_id).unwrap_or(false);
        say(diag, &format!("runner {} not stored: {err}", request.name));
        self.settle(&request.id, "failed", gone, "not_stored")
    }

    fn seal_and_put(
        &self,
        request: &Request,
        work: &Work,
        runner_id: u64,
        config: &str,
    ) -> Result<(), CoorError> {
        if !is_config(config) {
            return Err(CoorError::Protocol(
                "the runner config of GitHub has a wrong form".into(),
            ));
        }
        let purpose = Purpose {
            channel: self.channel.key(),
            object: request.id.clone(),
            recipient: request.host.clone(),
            expires_ms: request.expires_ms,
            labels: request.labels.clone(),
        };
        let secret = json!({"jit_config": config, "label_events": work.settings.label_events});
        let sealed = seal::seal(
            &self.key,
            &request.public_key,
            &purpose,
            secret.to_string().as_bytes(),
        )?;
        self.broker
            .call(json!({"op": "put", "id": request.id, "runner_id": runner_id, "secret": sealed}))
            .map(|_| ())
    }

    /// Delete the runner of an ended row on GitHub. Names are random, so a name is enough.
    fn clean_up(
        &self,
        entry: &Entry,
        scope: &Scope,
        runners: &[Runner],
        diag: &mut dyn Write,
    ) -> Result<(), CoorError> {
        if let Some(runner) = runners.iter().find(|runner| runner.name == entry.name) {
            if !self.github.delete(scope, runner.id)? {
                say(
                    diag,
                    &format!(
                        "runner {} has a job; its deletion is tried again",
                        entry.name
                    ),
                );
                return Ok(());
            }
        }
        self.settle(&entry.id, "finished", true, "deleted")
    }

    fn watch(
        &self,
        entry: &Entry,
        scope: &Scope,
        runners: &[Runner],
        now_ms: u64,
    ) -> Result<(), CoorError> {
        let age = now_ms.saturating_sub(entry.changed_ms);
        match runners.iter().find(|runner| runner.name == entry.name) {
            None if age >= GONE_MS => self.settle(&entry.id, "finished", true, "gone"),
            Some(runner) if !runner.online && !runner.busy && age >= LOST_MS => {
                let gone = self.github.delete(scope, runner.id)?;
                self.settle(&entry.id, "lost", gone, "offline")
            }
            _ => Ok(()),
        }
    }

    /// Send the list of GitHub to the broker, for `coor runner list` and the console.
    fn publish(&self, scope: &Scope) -> Result<(), CoorError> {
        let runners = self.github.runners(scope)?;
        let mut bytes = 0;
        let rows: Vec<Value> = runners
            .iter()
            .filter(|runner| is_plain(&runner.name, " ._()-"))
            .take(MAX_INVENTORY)
            .map(|runner| {
                let labels: Vec<&String> = runner
                    .labels
                    .iter()
                    .filter(|label| is_plain(label, " ._:/-"))
                    .take(100)
                    .collect();
                json!({
                    "id": runner.id,
                    "name": runner.name,
                    "status": if runner.online { "online" } else { "offline" },
                    "busy": runner.busy,
                    "labels": labels,
                })
            })
            .take_while(|row: &Value| {
                bytes += row.to_string().len() + 1;
                bytes <= MAX_INVENTORY_BYTES
            })
            .collect();
        self.broker
            .call(json!({"op": "inventory", "runners": rows}))
            .map(|_| ())
    }
}

/// The text form of the broker (worker/src/runner_rules.ts): 1 to 64 characters, the first one a letter or a digit.
fn is_plain(text: &str, others: &str) -> bool {
    text.len() <= 64
        && text.starts_with(|c: char| c.is_ascii_alphanumeric())
        && text
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || others.contains(c))
}

/// True for base64 text of a possible size.
pub(super) fn is_config(text: &str) -> bool {
    !text.is_empty()
        && text.len() <= MAX_CONFIG
        && text
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'+' | b'/' | b'='))
}
