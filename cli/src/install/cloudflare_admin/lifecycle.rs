//! Journal and order Cloudflare user token creation, verification and revocation for issue #40; https://developers.cloudflare.com/api/resources/user/subresources/tokens/.

use std::io::Write;
use std::time::{SystemTime, UNIX_EPOCH};

use super::super::clock;
use super::options::Options;
use super::store::Candidate;
use super::{api, connect, no_bootstrap, say, target, Api, CoorError, Entry, Store};
use crate::credentials::Token;

fn verify_id(api: &Api, expected: &str) -> Result<(), CoorError> {
    if api::verify(api)?.0 != expected {
        return Err(CoorError::Config(
            "verified token id differs from the expected id".into(),
        ));
    }
    Ok(())
}

fn expiry() -> Result<String, CoorError> {
    let now = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_err(|_| CoorError::Io("system clock is before 1970".into()))?;
    Ok(clock::utc_text(now.as_secs().saturating_add(90 * 86_400)))
}

/// Journal the new value before verification. The installer continues to use
/// the current entry while verification is pending.
fn candidate(
    store: &mut Store,
    index: usize,
    bootstrap: &Api,
    account: &str,
    init: bool,
) -> Result<Candidate, CoorError> {
    if let Some(existing) = &store.entries[index].candidate {
        return Ok(existing.clone());
    }
    let expires_on = expiry()?;
    let name = format!("coor-{}-deploy", store.entries[index].name);
    let created = api::create(bootstrap, account, &name, &expires_on)?;
    if store.entries.iter().any(|entry| {
        entry.api_token == created.value || entry.token_id.as_ref() == Some(&created.id)
    }) {
        return Err(CoorError::Config(
            "Cloudflare returned a credential already in the file".into(),
        ));
    }
    let pending = Candidate {
        id: created.id,
        value: created.value,
        expires_on,
    };
    let entry = &mut store.entries[index];
    entry.candidate = Some(pending.clone());
    entry.account_id = Some(account.to_owned());
    if init {
        entry.kind = Some("bootstrap".into());
    }
    if let Err(err) = store.save() {
        api::revoke(bootstrap, &pending.id)?;
        return Err(err);
    }
    Ok(pending)
}

fn prove_candidate(
    store: &mut Store,
    index: usize,
    base: &str,
    bootstrap: &Api,
    pending: &Candidate,
) -> Result<(), CoorError> {
    let token = Token::new(&pending.value)
        .ok_or_else(|| CoorError::Config("invalid pending deploy credential".into()))?;
    if let Err(err) = verify_id(&Api::new(base, &token), &pending.id) {
        if !err.is_transient() {
            api::revoke(bootstrap, &pending.id)?;
            store.entries[index].candidate = None;
            store.save()?;
        }
        return Err(err);
    }
    Ok(())
}

pub(super) fn init(
    store: &mut Store,
    name: &str,
    options: &Options,
    base: &str,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let deploy = store.index(name, false);
    let mut boot = store.index(name, true);
    let index = match deploy {
        Some(index) if store.entries[index].kind.as_deref() == Some("deploy") => index,
        _ => {
            let source = boot.or(deploy).ok_or_else(no_bootstrap)?;
            if boot.is_some() && deploy.is_some() {
                return Err(CoorError::Config(
                    "a legacy deploy credential already uses this name".into(),
                ));
            }
            let bootstrap = connect(base, &store.entries[source])?;
            let account = match &store.entries[source].account_id {
                Some(id) => id.to_ascii_lowercase(),
                None => api::discover(&bootstrap, options.account.as_deref())?,
            };
            let pending = candidate(store, source, &bootstrap, &account, true)?;
            prove_candidate(store, source, base, &bootstrap, &pending)?;
            let mut entry = store.entries[source].clone();
            entry.kind = Some("deploy".into());
            promote(&mut entry, pending);
            entry.extra.clear();
            store.entries[source].candidate = None;
            store.entries.push(entry);
            store.save()?;
            boot = Some(source);
            store.entries.len() - 1
        }
    };
    if let Some(source) = boot.filter(|_| options.revoke_bootstrap) {
        let entry = &store.entries[index];
        let id = entry
            .token_id
            .as_deref()
            .ok_or_else(|| CoorError::Config("the deploy credential has no token id".into()))?;
        verify_id(&connect(base, entry)?, id)?;
        let bootstrap = connect(base, &store.entries[source])?;
        let boot_id = api::verify(&bootstrap)?.0;
        if boot_id == id {
            return Err(CoorError::Config(
                "bootstrap and deploy token ids must differ".into(),
            ));
        }
        store.sync_directory()?;
        api::revoke(&bootstrap, &boot_id)?;
        store.entries.remove(source);
        store.save()?;
    }
    say(out, "deploy credential is ready")
}

fn promote(entry: &mut Entry, pending: Candidate) {
    entry.api_token = pending.value;
    entry.token_id = Some(pending.id);
    entry.expires_on = Some(pending.expires_on);
    entry.candidate = None;
}

pub(super) fn rotate(
    store: &mut Store,
    name: &str,
    base: &str,
    out: &mut dyn Write,
) -> Result<(), CoorError> {
    let index = store
        .index(name, false)
        .ok_or_else(|| CoorError::Config("run init first".into()))?;
    let entry = &store.entries[index];
    let current_id = entry
        .token_id
        .clone()
        .filter(|_| entry.kind.as_deref() == Some("deploy"))
        .ok_or_else(|| {
            CoorError::Config("rotation requires a deploy credential from init".into())
        })?;
    let account = target(entry, "")?.account_id;
    let source = store.index(name, true).ok_or_else(no_bootstrap)?;
    let boot = &store.entries[source];
    if boot
        .account_id
        .as_ref()
        .is_some_and(|id| !id.eq_ignore_ascii_case(&account))
        || boot.api_token == entry.api_token
    {
        return Err(CoorError::Config(
            "bootstrap entry does not match the deploy account".into(),
        ));
    }
    let bootstrap = connect(base, boot)?;
    let old_id = match &entry.previous_token_id {
        Some(id) => {
            verify_id(&connect(base, entry)?, &current_id)?;
            id.clone()
        }
        None => {
            let now = clock::utc_now();
            if entry.expires_on.as_ref().is_none_or(|expiry| expiry > &now) {
                verify_id(&connect(base, entry)?, &current_id)?;
            }
            let pending = candidate(store, index, &bootstrap, &account, false)?;
            prove_candidate(store, index, base, &bootstrap, &pending)?;
            let entry = &mut store.entries[index];
            promote(entry, pending);
            entry.previous_token_id = Some(current_id.clone());
            store.save()?;
            current_id
        }
    };
    store.sync_directory()?;
    api::revoke(&bootstrap, &old_id)?;
    store.entries[index].previous_token_id = None;
    store.save()?;
    say(out, "deploy credential rotated")
}
