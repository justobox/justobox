use std::time::Duration;

const UPLOAD_TIMEOUT: Duration = Duration::from_secs(120);

use crate::{
    browser,
    http::{read_body_with_timeout, Request, Response},
    web_connection::Connection,
};
use justobox_server::{
    attachments::{self, UploadError},
    configuration::Origin,
};

pub(crate) fn handle(stream: &mut Connection, request: &Request, origin: &Origin) -> Response {
    let Some(session) = &request.session else {
        return failure(UploadError::Unauthorized);
    };
    if !browser::same_origin(request, origin) {
        return browser::forbidden(origin);
    }
    let caller = match justobox_server::browser_auth::authenticate(session) {
        Ok(Some(caller)) => caller,
        Ok(None) => return failure(UploadError::Unauthorized),
        Err(_) => return failure(UploadError::Unavailable),
    };
    if request.length > attachments::MAX_UPLOAD_JSON_BYTES {
        return Response::text("413 Content Too Large", "Choose a smaller attachment.\n");
    }
    if request.content_type.as_deref() != Some("application/json") {
        return Response::text("415 Unsupported Media Type", "Expected JSON.\n");
    }
    let Some(key) = browser::idempotency_key(request) else {
        return Response::text("400 Bad Request", "A valid Idempotency-Key is required.\n");
    };
    let Ok(body) = read_body_with_timeout(stream, request.length, UPLOAD_TIMEOUT) else {
        return Response::text("400 Bad Request", "The upload was incomplete.\n");
    };
    match attachments::upload(session, caller, key, &body) {
        Ok(attachment) => Response::json(attachment),
        Err(error) => failure(error),
    }
}

fn failure(error: UploadError) -> Response {
    let (status, message) = match error {
        UploadError::Unauthorized => ("401 Unauthorized", "Sign in to attach files.\n"),
        UploadError::Invalid => (
            "422 Unprocessable Content",
            "Check the attachment name and size.\n",
        ),
        UploadError::Conflict => ("409 Conflict", "Start a new upload for this file.\n"),
        UploadError::Quota => (
            "429 Too Many Requests",
            "Attachment storage is full. Try again later.\n",
        ),
        UploadError::Unavailable => (
            "503 Service Unavailable",
            "Attachment storage is unavailable. Try again later.\n",
        ),
    };
    Response::text(status, message)
}
