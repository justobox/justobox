use super::{arguments::*, storage::Snapshot};
use justobox_server::{auth::Identity, mailbox::Error};
use serde::Serialize;
use serde_json::value::RawValue;

type MethodResult = Result<Output, &'static str>;

#[derive(Serialize)]
#[serde(untagged)]
pub enum Output {
    Mailboxes(GetResponse<Mailbox>),
    Query(QueryResponse),
    Emails(GetResponse<Email>),
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GetResponse<T> {
    account_id: String,
    state: String,
    list: Vec<T>,
    not_found: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct QueryResponse {
    account_id: String,
    query_state: String,
    can_calculate_changes: bool,
    position: i64,
    ids: Vec<String>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Mailbox {
    id: &'static str,
    #[serde(skip_serializing_if = "Option::is_none")]
    name: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    role: Option<&'static str>,
    #[serde(skip_serializing_if = "Option::is_none")]
    parent_id: Option<()>,
    #[serde(skip_serializing_if = "Option::is_none")]
    sort_order: Option<u8>,
    #[serde(skip_serializing_if = "Option::is_none")]
    is_subscribed: Option<bool>,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Email {
    id: String,
    #[serde(skip_serializing_if = "Option::is_none")]
    size: Option<i32>,
    #[serde(skip_serializing_if = "Option::is_none")]
    mailbox_ids: Option<InboxMembership>,
}

#[derive(Serialize)]
struct InboxMembership {
    inbox: bool,
}

pub fn invoke(
    name: &str,
    args: &RawValue,
    identity: &Identity,
    store: &mut Snapshot,
) -> Result<MethodResult, Error> {
    if !["Mailbox/get", "Email/query", "Email/get"].contains(&name) {
        return Ok(Err("unknownMethod"));
    }
    let account: Account = match parse(args) {
        Ok(account) => account,
        Err(kind) => return Ok(Err(kind)),
    };
    if account.account_id != identity.account.to_string() {
        return Ok(Err("accountNotFound"));
    }
    match name {
        "Mailbox/get" => Ok(mailboxes(args, account.account_id)),
        "Email/query" => query(args, account.account_id, store),
        _ => emails(args, account.account_id, store),
    }
}

fn mailboxes(args: &RawValue, account_id: String) -> MethodResult {
    let args: Get = parse(args)?;
    let properties = args.properties(&[
        "id",
        "name",
        "role",
        "parentId",
        "sortOrder",
        "isSubscribed",
    ])?;
    let ids = args.ids()?.unwrap_or_else(|| vec!["inbox".into()]);
    let includes = |property: &str| properties.iter().any(|name| name == property);
    let mailbox = Mailbox {
        id: "inbox",
        name: includes("name").then_some("Inbox"),
        role: includes("role").then_some("inbox"),
        parent_id: includes("parentId").then_some(()),
        sort_order: includes("sortOrder").then_some(0),
        is_subscribed: includes("isSubscribed").then_some(true),
    };
    Ok(Output::Mailboxes(GetResponse {
        account_id,
        state: "inbox-v1".into(),
        list: ids
            .iter()
            .any(|id| id == "inbox")
            .then_some(mailbox)
            .into_iter()
            .collect(),
        not_found: ids.into_iter().filter(|id| id != "inbox").collect(),
    }))
}

fn query(args: &RawValue, account_id: String, store: &mut Snapshot) -> Result<MethodResult, Error> {
    let args = match parse::<Query>(args).and_then(Query::validate) {
        Ok(args) => args,
        Err(kind) => return Ok(Err(kind)),
    };
    let ids = store.page(args.position, args.limit)?;
    Ok(Ok(Output::Query(QueryResponse {
        account_id,
        query_state: store.state.clone(),
        can_calculate_changes: false,
        position: args.position,
        ids,
    })))
}

fn email_arguments(args: &RawValue) -> Result<(Vec<String>, Vec<String>), &'static str> {
    let args: Get = parse(args)?;
    let ids = args.ids()?.ok_or("invalidArguments")?;
    let properties = args.properties(&["id", "size", "mailboxIds"])?;
    Ok((ids, properties))
}

fn emails(
    args: &RawValue,
    account_id: String,
    store: &mut Snapshot,
) -> Result<MethodResult, Error> {
    let (ids, properties) = match email_arguments(args) {
        Ok(values) => values,
        Err(kind) => return Ok(Err(kind)),
    };
    let numeric: Vec<i64> = ids.iter().filter_map(|id| id.parse().ok()).collect();
    let rows = store.sizes(&numeric)?;
    let includes = |property: &str| properties.iter().any(|name| name == property);
    let mut list = Vec::<Email>::new();
    let mut not_found = Vec::new();
    for id in ids {
        if list.iter().any(|item| item.id == id) || not_found.contains(&id) {
            continue;
        }
        match rows.iter().find(|(found, _)| found == &id) {
            Some((_, size)) => list.push(Email {
                id,
                size: includes("size").then_some(*size),
                mailbox_ids: includes("mailboxIds").then_some(InboxMembership { inbox: true }),
            }),
            None => not_found.push(id),
        }
    }
    Ok(Ok(Output::Emails(GetResponse {
        account_id,
        state: store.state.clone(),
        list,
        not_found,
    })))
}
