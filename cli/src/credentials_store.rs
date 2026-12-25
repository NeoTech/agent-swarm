//! The writes of `<home>/credentials` (file mode 0600, one CLI writer at a time); rule from AGENTS.md ("No secret in the log"), TOML v1.0 syntax.

use std::collections::{BTreeMap, HashSet};
use std::path::Path;

use super::{
    broker, invalid, read, CredentialsFile, Table, Token, CREDENTIALS_FILE, MAX_FILE_BYTES,
};
use crate::channel::Channel;
use crate::endpoint::Endpoint;
use crate::error::CoorError;

/// Replace just the credential for this channel, with the broker that made it.
pub(crate) fn store_channel(
    home: &Path,
    channel: &Channel,
    endpoint: &Endpoint,
    token: &Token,
) -> Result<(), CoorError> {
    store_scoped(home, channel, Some(endpoint), token, Table::Agent)
}

/// Save the console session separately from agent credentials.
pub(crate) fn store_console(
    home: &Path,
    channel: &Channel,
    endpoint: &Endpoint,
    token: &Token,
) -> Result<(), CoorError> {
    store_scoped(home, channel, Some(endpoint), token, Table::Console)
}

pub(super) fn store_scoped(
    home: &Path,
    channel: &Channel,
    endpoint: Option<&Endpoint>,
    token: &Token,
    table: Table,
) -> Result<(), CoorError> {
    let address = endpoint.map(Endpoint::base_url).transpose()?;
    change(home, |file| {
        let path = home.join(CREDENTIALS_FILE);
        let selected = match table {
            Table::Console => &mut file.console_tokens,
            Table::Runner => &mut file.runner_tokens,
            Table::Agent => &mut file.tokens,
        };
        let mut keys = HashSet::new();
        for (name, value) in selected.iter() {
            let key = Channel::parse(name)
                .map_err(|_| invalid(&path, "tokens"))?
                .key();
            if !keys.insert(key) || Token::new(value).is_none() {
                return Err(invalid(&path, "tokens"));
            }
        }
        let key = channel.key();
        selected.retain(|name, _| !name.eq_ignore_ascii_case(&key));
        selected.insert(key, token.0.clone());
        if let (Some(slot), Some(address)) = (broker::slot(table, channel), address) {
            file.brokers.insert(slot, address);
        }
        // The other credentials keep the broker that they have now.
        broker::complete(home, file)
    })?;
    // The file holds the token: a later error must not revoke it (#254).
    crate::issued::stored(token);
    Ok(())
}

/// Read the file, change it and replace it. A lock serializes CLI writers.
pub(super) fn change(
    home: &Path,
    edit: impl FnOnce(&mut CredentialsFile) -> Result<(), CoorError>,
) -> Result<(), CoorError> {
    crate::cursor::create_private_dir(home)?;
    let path = home.join(CREDENTIALS_FILE);
    let failed = |err: std::io::Error| {
        CoorError::Io(format!(
            "cannot lock credentials in {}: {}",
            home.display(),
            err.kind()
        ))
    };
    let lock = std::fs::File::options()
        .write(true)
        .create(true)
        .truncate(false)
        .open(home.join("credentials.lock"))
        .map_err(failed)?;
    lock.lock().map_err(failed)?;
    let mut file = match std::fs::symlink_metadata(&path) {
        Ok(meta) if meta.is_file() => read(home)?.1,
        Ok(_) => {
            return Err(CoorError::Config(
                "credentials must be a regular file".into(),
            ))
        }
        Err(err) if err.kind() == std::io::ErrorKind::NotFound => CredentialsFile::default(),
        Err(err) => {
            return Err(CoorError::Io(format!(
                "cannot inspect credentials: {}",
                err.kind()
            )))
        }
    };
    edit(&mut file)?;
    let text = text_of(&path, file)?;
    if text.len() as u64 > MAX_FILE_BYTES {
        return Err(CoorError::Config(
            "updated credentials file is too large".into(),
        ));
    }
    crate::install::secret_file::replace_private(&path, &text)
}

/// The text of the file. A validated visible ASCII string has the same quoted
/// form in TOML and JSON.
fn text_of(path: &Path, file: CredentialsFile) -> Result<String, CoorError> {
    use std::fmt::Write as _;
    let format = |_| CoorError::Io("cannot format credentials".into());
    let mut text = String::new();
    for (key, value) in [
        ("token", file.token),
        ("admin_secret", file.admin_secret),
        ("model_key", file.model_key),
    ] {
        if let Some(value) = value {
            if Token::new(&value).is_none() {
                return Err(invalid(path, "token"));
            }
            writeln!(text, "{key} = {value:?}").map_err(format)?;
        }
    }
    let table = |text: &mut String, name: &str, values: BTreeMap<String, String>| {
        writeln!(text, "[{name}]").map_err(format)?;
        for (key, value) in values {
            if Token::new(&value).is_none() {
                return Err(invalid(path, name));
            }
            writeln!(text, "{key:?} = {value:?}").map_err(format)?;
        }
        Ok(())
    };
    table(&mut text, "tokens", file.tokens)?;
    table(&mut text, "console_tokens", file.console_tokens)?;
    table(&mut text, "runner_tokens", file.runner_tokens)?;
    if !file.brokers.is_empty() {
        table(&mut text, "brokers", file.brokers)?;
    }
    Ok(text)
}
