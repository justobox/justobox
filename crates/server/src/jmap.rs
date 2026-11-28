//! Deliberately partial JMAP read API; no MIME parsing, mutations or discovery yet.

mod arguments;
mod methods;
mod storage;

use justobox_server::auth::Identity;
use serde_json::{json, Value};

const CORE: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";

pub(crate) fn state(identity: &Identity) -> Result<String, justobox_server::mailbox::Error> {
    Ok(storage::Snapshot::new(identity)?.state)
}

pub enum Failure {
    Invalid,
    Unavailable,
}

pub fn execute(identity: Identity, body: &[u8]) -> Result<Value, Failure> {
    let request: Value = serde_json::from_slice(body).map_err(|_| Failure::Invalid)?;
    let calls = validate(&request).ok_or(Failure::Invalid)?;
    let mut store = storage::Snapshot::new(&identity).map_err(|_| Failure::Unavailable)?;
    let mut responses = Vec::new();
    for call in calls {
        let name = call[0].as_str().ok_or(Failure::Invalid)?;
        let result = methods::invoke(name, &call[1], &identity, &mut store)
            .map_err(|_| Failure::Unavailable)?;
        let (method, value) = match result {
            Ok(value) => (name, value),
            Err(kind) => ("error", json!({"type": kind})),
        };
        responses.push(json!([method, value, call[2]]));
    }
    Ok(json!({"methodResponses": responses, "sessionState": "local-read-v1"}))
}

fn validate(request: &Value) -> Option<&Vec<Value>> {
    let object = request.as_object()?;
    if object
        .keys()
        .any(|key| !["using", "methodCalls"].contains(&key.as_str()))
    {
        return None;
    }
    let using = request.get("using")?.as_array()?;
    if !using.contains(&json!(CORE))
        || !using.contains(&json!(MAIL))
        || using.iter().any(|value| value != CORE && value != MAIL)
    {
        return None;
    }
    let calls = request.get("methodCalls")?.as_array()?;
    if calls.len() > 16 || calls.iter().any(|call| !valid_call(call)) {
        return None;
    }
    Some(calls)
}

fn valid_call(call: &Value) -> bool {
    call.as_array().is_some_and(|items| {
        items.len() == 3 && items[0].is_string() && items[1].is_object() && items[2].is_string()
    })
}
