//! The broker of each stored credential (NeoTech/agent-swarm#649): the `[brokers]` table of `<home>/credentials`, TOML v1.0; the address form is the one of `endpoint.rs`.

use std::path::Path;

use super::{read, store, CredentialsFile, Table, CREDENTIALS_FILE};
use crate::channel::Channel;
use crate::endpoint::Endpoint;
use crate::error::CoorError;
use crate::settings::CONFIG_FILE;

/// The keys of the two credentials that are not in a table.
pub(super) const TOKEN: &str = "token";
pub(super) const ADMIN_SECRET: &str = "admin_secret";

/// The key in `[brokers]` of the credential of one channel. A runner token
/// goes to GitHub only, so it has no broker.
pub(super) fn slot(table: Table, channel: &Channel) -> Option<String> {
    let name = match table {
        Table::Agent => "tokens",
        Table::Console => "console_tokens",
        Table::Runner => return None,
    };
    Some(format!("{name}.{}", channel.key()))
}

/// The keys of all broker credentials that the file has.
fn slots(file: &CredentialsFile) -> Vec<String> {
    let single = [
        (TOKEN, file.token.is_some()),
        (ADMIN_SECRET, file.admin_secret.is_some()),
    ];
    let mut found: Vec<String> = single
        .into_iter()
        .filter(|(_, present)| *present)
        .map(|(name, _)| name.to_string())
        .collect();
    for (table, tokens) in [
        (Table::Agent, &file.tokens),
        (Table::Console, &file.console_tokens),
    ] {
        found.extend(
            tokens
                .keys()
                .filter_map(|name| Channel::parse(name).ok())
                .filter_map(|channel| slot(table, &channel)),
        );
    }
    found
}

/// The broker of config.toml in the same folder. A credential without a
/// `[brokers]` entry (written by hand, or by an older coor) belongs to it.
fn configured(home: &Path) -> Option<Endpoint> {
    let text = std::fs::read_to_string(home.join(CONFIG_FILE)).ok()?;
    let table: toml::Table = toml::from_str(text.trim_start_matches('\u{FEFF}')).ok()?;
    Endpoint::parse(table.get("worker_url")?.as_str()?).ok()
}

/// Refuse a credential that is for another broker than `endpoint`. With no
/// entry and no broker in config.toml, the address that the user gives counts.
pub(super) fn check(
    path: &Path,
    file: &CredentialsFile,
    slot: &str,
    endpoint: &Endpoint,
) -> Result<(), CoorError> {
    let own = match file.brokers.get(slot) {
        Some(text) => Endpoint::parse(text).map_err(|_| {
            CoorError::Config(format!(
                "[brokers] {slot:?} in {} is not a broker address",
                path.display()
            ))
        })?,
        None => match path.parent().and_then(configured) {
            Some(own) => own,
            None => return Ok(()),
        },
    };
    if own.same_broker(endpoint) {
        return Ok(());
    }
    let (own, asked) = (own.base_url()?, endpoint.base_url()?);
    Err(CoorError::Config(format!(
        "the stored {slot} is for the broker {own}, not for {asked}: sign in there with coor login, or, if it is the same broker, set {slot:?} = {asked:?} below [brokers] in {}",
        path.display()
    )))
}

/// Give each credential without an entry the broker of config.toml, and drop
/// each entry without a credential.
pub(super) fn complete(home: &Path, file: &mut CredentialsFile) -> Result<(), CoorError> {
    let present = slots(file);
    file.brokers.retain(|name, _| present.contains(name));
    if let Some(own) = configured(home) {
        let own = own.base_url()?;
        for name in present {
            file.brokers.entry(name).or_insert_with(|| own.clone());
        }
    }
    Ok(())
}

/// Write the broker of each credential before config.toml gets another one.
pub(crate) fn keep_brokers(home: &Path) -> Result<(), CoorError> {
    if !home.join(CREDENTIALS_FILE).is_file() || configured(home).is_none() {
        return Ok(());
    }
    store::change(home, |file| complete(home, file))
}

/// True when the folder has a credential whose broker is not known: it has no
/// entry, and config.toml has no broker. The token that a sign-in for
/// `channel` replaces does not count.
pub(crate) fn has_unknown_broker(home: &Path, channel: &Channel) -> Result<bool, CoorError> {
    if !home.join(CREDENTIALS_FILE).is_file() || configured(home).is_some() {
        return Ok(false);
    }
    let (_, file) = read(home)?;
    let replaced = slot(Table::Agent, channel);
    Ok(slots(&file)
        .into_iter()
        .any(|name| !file.brokers.contains_key(&name) && Some(&name) != replaced.as_ref()))
}

#[cfg(test)]
#[path = "credentials_broker_tests.rs"]
mod tests;
