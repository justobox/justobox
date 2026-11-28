use crate::{
    browser,
    http::{read_body, Request, Response},
};
use justobox_server::{
    configuration::Origin,
    mail_submission::{BrowserError, Composition},
};
use std::net::TcpStream;

pub(crate) fn send(stream: &mut TcpStream, request: &Request, origin: &Origin) -> Response {
    let Some(session) = &request.session else {
        return Response::text("401 Unauthorized", "Sign in to send mail.\n");
    };
    if !browser::same_origin(request, origin) {
        return browser::forbidden();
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
    stream: &mut TcpStream,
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
    let key = request
        .fields
        .get("idempotency-key")
        .filter(|key| {
            key.len() == 32
                && key
                    .bytes()
                    .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
        })
        .ok_or_else(|| {
            Response::text("400 Bad Request", "A valid Idempotency-Key is required.\n")
        })?;
    let body = read_body(stream, request.length)
        .map_err(|_| Response::text("400 Bad Request", "The request was incomplete.\n"))?;
    let composition = Composition::parse(&body).ok_or_else(|| {
        Response::text(
            "422 Unprocessable Content",
            "Check the recipient addresses, subject, and message length.\n",
        )
    })?;
    Ok((key, composition))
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
        BrowserError::Unavailable => Response::text(
            "503 Service Unavailable",
            "Sending is temporarily unavailable. Retry this message.\n",
        ),
    }
}
