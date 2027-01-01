use crate::{
    http::{Request, Response},
    Error,
};
use justobox_server::{browser_auth, configuration::Origin, database, smtp::normalize_address};
use postgres::Client;
use serde::{Deserialize, Serialize};

const INVITE_LIFETIME_SECONDS: i32 = 24 * 60 * 60;
const MAX_PENDING_INVITES: i32 = 100;
const ACCOUNT_LIST_LIMIT: i32 = 200;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteRequest {
    email: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct InviteToken {
    token: String,
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Redemption {
    token: String,
    password: String,
}

#[derive(Serialize)]
struct Account {
    email: String,
    active: bool,
    administrator: bool,
}

#[derive(Serialize)]
#[serde(rename_all = "camelCase")]
struct InviteLink {
    invite_url: String,
    expires_in_seconds: i32,
}

#[derive(Serialize)]
struct InviteAddress {
    email: String,
}

fn connect() -> Result<Client, Error> {
    database::connect(
        database::Role::Runtime,
        database::Application::AccountInvites,
    )
}

fn unavailable() -> Response {
    Response::text(
        "503 Service Unavailable",
        "Account management is temporarily unavailable.
",
    )
}

fn invalid_link() -> Response {
    Response::text(
        "403 Forbidden",
        "This invite is invalid, expired, or used. Ask the administrator for a new link.
",
    )
}

fn authenticated(
    session: Option<&str>,
    action: impl FnOnce(&str, &mut Client) -> Result<Response, Error>,
) -> Response {
    let Some(session) = session else {
        return Response::text(
            "401 Unauthorized",
            "Sign in as the administrator.
",
        );
    };
    connect()
        .and_then(|mut db| action(session, &mut db))
        .unwrap_or_else(|_| unavailable())
}

pub(crate) fn list(request: &Request) -> Response {
    authenticated(request.session.as_deref(), |session, db| {
        let mut tx = db.transaction()?;
        let tenant: Option<i64> = tx
            .query_one("SELECT justobox.invite_admin_tenant($1)", &[&session])?
            .get(0);
        if tenant.is_none() {
            return Ok(Response::text(
                "403 Forbidden",
                "Administrator access is required.
",
            ));
        }
        let accounts: Vec<_> = tx
            .query(
                "SELECT email,active,administrator FROM justobox.invite_accounts($1,$2)",
                &[&session, &ACCOUNT_LIST_LIMIT],
            )?
            .into_iter()
            .map(|row| Account {
                email: row.get(0),
                active: row.get(1),
                administrator: row.get(2),
            })
            .collect();
        tx.commit()?;
        Ok(Response::json(accounts))
    })
}

pub(crate) fn issue(request: &Request, origin: &Origin, body: &[u8]) -> Response {
    authenticated(request.session.as_deref(), |session, db| {
        let email = serde_json::from_slice::<InviteRequest>(body)
            .ok()
            .and_then(|value| normalize_address(value.email.trim()));
        let Some(email) = email else {
            return Ok(Response::text(
                "400 Bad Request",
                "Enter a valid mailbox address.
",
            ));
        };
        let token = browser_auth::random_token()?;
        let status: String = db
            .query_one(
                "SELECT justobox.issue_account_invite($1,$2,$3,$4,$5)",
                &[
                    &session,
                    &email,
                    &token,
                    &INVITE_LIFETIME_SECONDS,
                    &MAX_PENDING_INVITES,
                ],
            )?
            .get(0);
        Ok(issue_response(&status, origin, &token))
    })
}

fn issue_response(status: &str, origin: &Origin, token: &str) -> Response {
    match status {
        "issued" => Response::json(InviteLink {
            invite_url: format!("{}/setup#invite={token}", origin.as_str()),
            expires_in_seconds: INVITE_LIFETIME_SECONDS,
        }),
        "forbidden" => Response::text(
            "403 Forbidden",
            "Administrator access is required.
",
        ),
        "exists" => Response::text(
            "409 Conflict",
            "That mailbox already exists.
",
        ),
        "limit" => Response::text(
            "409 Conflict",
            "Too many pending invites. Wait for one to expire and try again.
",
        ),
        _ => unavailable(),
    }
}

fn valid_token(token: &str) -> bool {
    token.len() == 64
        && token
            .bytes()
            .all(|byte| byte.is_ascii_digit() || (b'a'..=b'f').contains(&byte))
}

fn email(db: &mut Client, token: &str) -> Result<Option<String>, Error> {
    Ok(db
        .query_one("SELECT justobox.account_invite_email($1)", &[&token])?
        .get(0))
}

pub(crate) fn preview(body: &[u8]) -> Response {
    let Ok(InviteToken { token }) = serde_json::from_slice(body) else {
        return invalid_link();
    };
    if !valid_token(&token) {
        return invalid_link();
    }
    match connect().and_then(|mut db| email(&mut db, &token)) {
        Ok(Some(email)) => Response::json(InviteAddress { email }),
        Ok(None) => invalid_link(),
        Err(_) => unavailable(),
    }
}

pub(crate) fn redeem(body: &[u8]) -> Response {
    let Ok(Redemption { token, password }) = serde_json::from_slice(body) else {
        return Response::text(
            "400 Bad Request",
            "Send the invite token and a password.
",
        );
    };
    if !valid_token(&token) {
        return invalid_link();
    }
    if !(12..=1024).contains(&password.len()) {
        return Response::text(
            "400 Bad Request",
            "Choose a password between 12 and 1,024 bytes.
",
        );
    }
    redeem_valid(&token, &password).unwrap_or_else(|_| unavailable())
}

fn redeem_valid(token: &str, password: &str) -> Result<Response, Error> {
    let mut db = connect()?;
    if email(&mut db, token)?.is_none() {
        return Ok(invalid_link());
    }
    let phc = browser_auth::hash_password(password.as_bytes())?;
    let result: Option<String> = db
        .query_one(
            "SELECT justobox.redeem_account_invite($1,$2)",
            &[&token, &phc],
        )?
        .get(0);
    Ok(result.map_or_else(invalid_link, |email| {
        Response::json(InviteAddress { email })
    }))
}
