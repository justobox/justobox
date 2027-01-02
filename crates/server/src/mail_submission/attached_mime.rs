use crate::attachments::File;
use base64::{engine::general_purpose::STANDARD, Engine};
use std::fmt::Write;

pub(super) fn append(message: &mut String, boundary: &str, body: &str, files: &[File]) {
    let _ = write!(
        message,
        "Content-Type: multipart/mixed; boundary=\"{boundary}\"\r\n\r\n--{boundary}\r\n"
    );
    text(message, body);
    for file in files {
        let _ = write!(message, "--{boundary}\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment;\r\n filename*=UTF-8''");
        for byte in file.reference.filename.bytes() {
            let _ = write!(message, "%{byte:02X}");
        }
        message.push_str("\r\nContent-Transfer-Encoding: base64\r\n\r\n");
        base64_lines(message, &file.bytes);
    }
    let _ = write!(message, "--{boundary}--\r\n");
}

pub(super) fn text(message: &mut String, body: &str) {
    message.push_str(
        "Content-Type: text/plain; charset=UTF-8\r\nContent-Transfer-Encoding: base64\r\n\r\n",
    );
    let body = body
        .replace("\r\n", "\n")
        .replace('\r', "\n")
        .replace('\n', "\r\n");
    base64_lines(message, body.as_bytes());
}

fn base64_lines(message: &mut String, bytes: &[u8]) {
    for line in bytes.chunks(57) {
        message.push_str(&STANDARD.encode(line));
        message.push_str("\r\n");
    }
}
