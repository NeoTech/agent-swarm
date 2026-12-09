//! The `--after` option of `coor queue merge enqueue` (#186): a comma list of PR numbers, checked as the broker checks it (docs/protocol.md, section 20).

use crate::error::CoorError;
use crate::queue_parse::number;
use serde_json::{json, Map, Value};

/// The most dependencies of one merge entry; the broker checks the same cap (#186).
const MAX_AFTER: usize = 16;

/// Add the PRs of one `--after` value (a comma list) to the dependency list of the body.
pub(crate) fn after(body: &mut Map<String, Value>, text: &str) -> Result<(), CoorError> {
    let list = body.entry("after").or_insert_with(|| json!([]));
    let Value::Array(items) = list else {
        return Err(CoorError::Usage("repeated queue option".into()));
    };
    for part in text.split(',') {
        let pr = number(part.trim(), crate::lease_key::MAX_NUMBER)?;
        if items.contains(&pr) {
            return Err(CoorError::Usage("--after names a PR two times".into()));
        }
        items.push(pr);
    }
    if items.len() > MAX_AFTER {
        return Err(CoorError::Usage(format!(
            "--after takes at most {MAX_AFTER} PRs"
        )));
    }
    Ok(())
}
