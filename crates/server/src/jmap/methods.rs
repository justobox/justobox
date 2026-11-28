use super::{arguments::*, storage::Snapshot};
use justobox_server::{auth::Identity, mailbox::Error};
use serde_json::{json, Value};

pub fn invoke(
    name: &str,
    args: &Value,
    identity: &Identity,
    store: &mut Snapshot,
) -> Result<MethodResult, Error> {
    if !["Mailbox/get", "Email/query", "Email/get"].contains(&name) {
        return Ok(Err("unknownMethod"));
    }
    let Some(account) = args.get("accountId").and_then(Value::as_str) else {
        return Ok(Err("invalidArguments"));
    };
    if account != identity.account.to_string() {
        return Ok(Err("accountNotFound"));
    }
    match name {
        "Mailbox/get" => Ok(mailboxes(args)),
        "Email/query" => query(args, store),
        _ => emails(args, store),
    }
}

fn mailboxes(args: &Value) -> MethodResult {
    keys(args, &["accountId", "ids", "properties"])?;
    let properties = properties(
        args,
        &[
            "id",
            "name",
            "role",
            "parentId",
            "sortOrder",
            "isSubscribed",
        ],
    )?;
    let ids = match args.get("ids") {
        None | Some(Value::Null) => vec!["inbox".into()],
        Some(value) => strings(value)?,
    };
    let mailbox = select(
        json!({"id":"inbox", "name":"Inbox", "role":"inbox", "parentId":null,
        "sortOrder":0, "isSubscribed":true}),
        &properties,
    );
    let list: Vec<_> = ids
        .contains(&"inbox".into())
        .then_some(mailbox)
        .into_iter()
        .collect();
    let missing: Vec<_> = ids.into_iter().filter(|id| id != "inbox").collect();
    Ok(json!({"accountId":args["accountId"], "state":"inbox-v1", "list":list, "notFound":missing}))
}

fn query(args: &Value, store: &mut Snapshot) -> Result<MethodResult, Error> {
    let parsed = (|| {
        keys(args, &["accountId", "position", "limit"])?;
        Ok::<_, &'static str>((
            number(args, "position", 0, 10000)?,
            number(args, "limit", 100, 100)?,
        ))
    })();
    let (position, limit) = match parsed {
        Ok(values) => values,
        Err(kind) => return Ok(Err(kind)),
    };
    let ids = store.page(position, limit)?;
    Ok(Ok(
        json!({"accountId":args["accountId"], "queryState":store.state,
        "canCalculateChanges":false, "position":position, "ids":ids}),
    ))
}

fn email_arguments(args: &Value) -> Result<(Vec<String>, Vec<String>), &'static str> {
    keys(args, &["accountId", "ids", "properties"])?;
    let ids = strings(args.get("ids").ok_or("invalidArguments")?)?;
    let properties = properties(args, &["id", "size", "mailboxIds"])?;
    Ok((ids, properties))
}

fn emails(args: &Value, store: &mut Snapshot) -> Result<MethodResult, Error> {
    let (ids, properties) = match email_arguments(args) {
        Ok(values) => values,
        Err(kind) => return Ok(Err(kind)),
    };
    let numeric: Vec<i64> = ids.iter().filter_map(|id| id.parse().ok()).collect();
    let rows = store.sizes(&numeric)?;
    let mut list = Vec::new();
    let mut missing = Vec::new();
    for id in ids {
        if list.iter().any(|item: &Value| item["id"] == id) || missing.contains(&id) {
            continue;
        }
        match rows.iter().find(|(found, _)| found == &id) {
            Some((_, size)) => list.push(select(
                json!({"id":id, "size":size, "mailboxIds":{"inbox":true}}),
                &properties,
            )),
            None => missing.push(id),
        }
    }
    Ok(Ok(
        json!({"accountId":args["accountId"], "state":store.state, "list":list, "notFound":missing}),
    ))
}
