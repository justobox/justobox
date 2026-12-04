//! Deliberately partial JMAP read API; no MIME parsing, mutations or discovery yet.

mod arguments;
mod methods;
mod storage;

use justobox_server::{
    auth::Identity,
    payload::{validate_json, Object},
};
use serde::{Deserialize, Serialize};
use serde_json::value::RawValue;

const MAX_METHOD_CALLS: usize = 16;
const CORE: &str = "urn:ietf:params:jmap:core";
const MAIL: &str = "urn:ietf:params:jmap:mail";

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Request<'a> {
    using: Vec<String>,
    #[serde(borrow)]
    method_calls: Vec<Call<'a>>,
}

#[derive(Deserialize)]
struct Call<'a>(String, #[serde(borrow)] &'a RawValue, String);

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Response {
    method_responses: Vec<MethodResponse>,
    session_state: &'static str,
}

#[derive(Serialize)]
struct MethodResponse(String, Reply, String);

#[derive(Serialize)]
#[serde(untagged)]
enum Reply {
    Method(methods::Output),
    Error { r#type: &'static str },
}

pub(crate) fn state(identity: &Identity) -> Result<String, justobox_server::mailbox::Error> {
    Ok(storage::Snapshot::new(identity)?.state)
}

pub enum Failure {
    Invalid,
    Unavailable,
}

fn calls(body: &[u8]) -> Result<Vec<Call<'_>>, Failure> {
    validate_json(body).map_err(|_| Failure::Invalid)?;
    let Object(request): Object<Request<'_>> =
        serde_json::from_slice(body).map_err(|_| Failure::Invalid)?;
    if !request.using.iter().any(|capability| capability == CORE)
        || !request.using.iter().any(|capability| capability == MAIL)
        || request
            .using
            .iter()
            .any(|capability| capability != CORE && capability != MAIL)
        || request.method_calls.len() > MAX_METHOD_CALLS
        || request.method_calls.iter().any(|call| {
            serde_json::from_str::<Object<serde::de::IgnoredAny>>(call.1.get()).is_err()
        })
    {
        return Err(Failure::Invalid);
    }
    Ok(request.method_calls)
}

pub fn execute(identity: Identity, body: &[u8]) -> Result<Response, Failure> {
    let calls = calls(body)?;
    let mut store = storage::Snapshot::new(&identity).map_err(|_| Failure::Unavailable)?;
    let mut method_responses = Vec::with_capacity(calls.len());
    for Call(name, args, id) in calls {
        let result = methods::invoke(&name, args, &identity, &mut store)
            .map_err(|_| Failure::Unavailable)?;
        let (method, reply) = match result {
            Ok(output) => (name, Reply::Method(output)),
            Err(kind) => ("error".into(), Reply::Error { r#type: kind }),
        };
        method_responses.push(MethodResponse(method, reply, id));
    }
    Ok(Response {
        method_responses,
        session_state: "local-read-v1",
    })
}

#[cfg(test)]
mod tests {
    use super::{calls, Failure};

    #[test]
    fn malformed_capabilities_and_deferred_arguments_reject_the_entire_request() {
        let cases = [
            r#"{"using":[{"urn:ietf:params:jmap:core":null},"urn:ietf:params:jmap:mail"],"methodCalls":[]}"#.to_string(),
            request(r#"{"ignored":"\uD800"}"#),
            request(r#"{"ignored":1e999}"#),
            request(&format!(r#"{{"ignored":{}0{}}}"#, "[".repeat(128), "]".repeat(128))),
        ];
        for body in cases {
            assert!(
                matches!(calls(body.as_bytes()), Err(Failure::Invalid)),
                "{body}"
            );
        }
    }

    fn request(arguments: &str) -> String {
        format!(
            r#"{{"using":["urn:ietf:params:jmap:core","urn:ietf:params:jmap:mail"],"methodCalls":[["Unknown/method",{arguments},"0"]]}}"#
        )
    }
}
