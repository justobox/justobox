use crate::web_connection::Connection;
use crate::{
    browser,
    http::{read_body, Request, Response},
};
use justobox_server::{
    configuration::Origin,
    mail_submission::{BrowserError, Composition, CompositionError},
};

pub(crate) fn readiness(request: &Request) -> Response {
    let Some(session) = &request.session else {
        return Response::text("401 Unauthorized", "Sign in to send mail.\n");
    };
    match justobox_server::mail_submission::browser_readiness(session) {
        Ok(status) => Response::json(status),
        Err(error) => failure(error),
    }
}

pub(crate) fn send(stream: &mut Connection, request: &Request, origin: &Origin) -> Response {
    let Some(session) = &request.session else {
        return Response::text("401 Unauthorized", "Sign in to send mail.\n");
    };
    if !browser::same_origin(request, origin) {
        return browser::forbidden(origin);
    }
    match parse(stream, request) {
        Ok((key, composition)) => match composition.send(session, key) {
            Ok(outcome) => Response::json(outcome),
            Err(error) => failure(error),
        },
        Err(response) => response,
    }
}

fn parse<'a>(
    stream: &mut Connection,
    request: &'a Request,
) -> Result<(&'a str, Composition), Response> {
    if request.length > 131_072 {
        return Err(Response::text(
            "413 Content Too Large",
            "Shorten the message and try again.\n",
        ));
    }
    if request.content_type.as_deref() != Some("application/json") {
        return Err(Response::text(
            "415 Unsupported Media Type",
            "Expected JSON.\n",
        ));
    }
    let key = browser::idempotency_key(request).ok_or_else(|| {
        Response::text("400 Bad Request", "A valid Idempotency-Key is required.\n")
    })?;
    let body = read_body(stream, request.length)
        .map_err(|_| Response::text("400 Bad Request", "The request was incomplete.\n"))?;
    let composition = Composition::parse(&body).map_err(composition_failure)?;
    Ok((key, composition))
}

fn composition_failure(error: CompositionError) -> Response {
    let message = match error {
        CompositionError::Invalid => {
            "Check the recipient addresses, subject, and message length.\n".to_owned()
        }
        CompositionError::TooManyRecipients { limit } => {
            format!("Use at most {limit} addresses per message.\n")
        }
    };
    Response::text("422 Unprocessable Content", &message)
}

fn failure(error: BrowserError) -> Response {
    match error {
        BrowserError::Unauthorized => Response::text("401 Unauthorized", "Sign in to send mail.\n"),
        BrowserError::AccountChanged => Response::text(
            "409 Conflict",
            "The signed-in account changed. Copy your message before reloading the inbox.\n",
        ),
        BrowserError::Conflict => Response::text(
            "409 Conflict",
            "This send key already belongs to another message.\n",
        ),
        BrowserError::OutboundDisabled => Response::text(
            "422 Unprocessable Content",
            "External sending is unavailable for this account. Check with your administrator.\n",
        ),
        BrowserError::RecipientUnavailable => Response::text(
            "422 Unprocessable Content",
            "A local recipient is unavailable. Check the recipient addresses.\n",
        ),
        BrowserError::QueueFull => Response::text(
            "429 Too Many Requests",
            "The external mail queue is full. Check Sent and retry when queued mail has cleared.\n",
        ),
        BrowserError::AttachmentUnavailable => Response::text(
            "422 Unprocessable Content",
            "An attachment is unavailable. Remove it and upload it again.\n",
        ),
        BrowserError::MessageTooLarge => Response::text(
            "413 Content Too Large",
            "Remove an attachment or shorten the message, then try again.\n",
        ),
        BrowserError::Unavailable => Response::text(
            "503 Service Unavailable",
            "Sending is temporarily unavailable. Retry this message.\n",
        ),
    }
}

pub(crate) fn undo(request: &Request, origin: &Origin) -> Response {
    let Some(session) = &request.session else {
        return Response::text("401 Unauthorized", "Sign in to undo a send.\n");
    };
    if !browser::same_origin(request, origin) {
        return browser::forbidden(origin);
    }
    let Some(id) = request
        .path
        .strip_prefix("/compose/undo/")
        .and_then(|id| id.parse::<i64>().ok())
        .filter(|id| *id > 0)
    else {
        return Response::text("404 Not Found", "Sent message unavailable.\n");
    };
    match justobox_server::mail_submission::undo(session, id) {
        Ok(Some(recipients)) => Response::json(recipients),
        Ok(None) => Response::text("404 Not Found", "Sent message unavailable.\n"),
        Err(BrowserError::Unauthorized) => {
            Response::text("401 Unauthorized", "Sign in to undo a send.\n")
        }
        Err(_) => Response::text(
            "503 Service Unavailable",
            "Undo could not be confirmed. Check Sent for delivery status.\n",
        ),
    }
}
