use justobox_server::mime::Content;

fn body(raw: &[u8]) -> serde_json::Value {
    serde_json::to_value(Content::parse(raw).unwrap().body(1).unwrap()).unwrap()
}

fn multipart(count: usize) -> String {
    let mut raw = "Content-Type: multipart/mixed; boundary=x\r\n\r\n".to_string();
    for _ in 0..count {
        raw.push_str("--x\r\nContent-Type: text/plain\r\n\r\nhello\r\n");
    }
    raw.push_str("--x--\r\n");
    raw
}

#[test]
fn when_mime_has_too_many_parts_it_is_rejected_but_a_bounded_message_is_readable() {
    assert!(Content::parse(multipart(64).as_bytes()).is_err());
    assert!(body(multipart(63).as_bytes())["text"]
        .as_str()
        .unwrap()
        .contains("hello"));
}

#[test]
fn when_multipart_nesting_exceeds_the_limit_it_is_rejected() {
    let mut raw = "Content-Type: text/plain\r\n\r\nhello".to_string();
    for depth in 0..9 {
        raw = format!("Content-Type: multipart/mixed; boundary=x{depth}\r\n\r\n--x{depth}\r\n{raw}\r\n--x{depth}--\r\n");
    }
    assert!(Content::parse(raw.as_bytes()).is_err());
}

#[test]
fn when_header_candidates_exceed_the_parse_budget_the_message_is_rejected() {
    let raw = format!("{}\r\nhello", "X-Header: value\r\n".repeat(257));
    assert!(Content::parse(raw.as_bytes()).is_err());
}

#[test]
fn when_nested_messages_hide_structure_in_encoded_data_extraction_is_rejected() {
    for raw in [
        "Content-Type: message/rfc822\r\nContent-Transfer-Encoding: base64\r\n\r\nU3ViamVjdDogbmVzdGVkDQoNCmhlbGxv",
        "Content-Type:\r\n message/rfc822\r\n\r\nSubject: nested\r\n\r\nhello",
        "Content-Type: multipart/digest; boundary=x\r\n\r\n--x\r\n\r\nSubject: nested\r\n\r\nhello\r\n--x--\r\n",
    ] {
        assert!(Content::parse(raw.as_bytes()).is_err());
    }
}

#[test]
fn when_a_malformed_boundary_glues_an_encoded_message_header_expansion_is_rejected() {
    let raw = concat!(
        "Content-Type: multipart/mixed; boundary=x\r\n\r\n",
        "--xContent-Type: message/rfc822\r\nContent-Transfer-Encoding: base64\r\n\r\n",
        "U3ViamVjdDogbmVzdGVkDQoNCmhlbGxv\r\n--x--\r\n"
    );
    assert!(Content::parse(raw.as_bytes()).is_err());
}

#[test]
fn when_a_plain_body_contains_markup_and_entities_the_html_representation_is_inert() {
    let result = body(b"Content-Type: text/plain\r\n\r\n<script x-data=evil> &lt;b&gt; \" '");
    assert_eq!(
        result["html"],
        "<pre>&lt;script x-data=evil&gt; &amp;lt;b&amp;gt; &quot; &#39;</pre>"
    );
}

#[test]
fn when_a_text_attachment_is_quoted_printable_its_decoded_octets_are_preserved() {
    let raw = b"Content-Type: text/plain; charset=iso-8859-1\r\nContent-Disposition: attachment; filename=legacy.txt\r\nContent-Transfer-Encoding: quoted-printable\r\n\r\n=E9=0D=0A";
    let content = Content::parse(raw).unwrap();
    let metadata = body(raw);
    let id = metadata["attachments"][0]["id"]
        .as_str()
        .unwrap()
        .parse()
        .unwrap();
    assert_eq!(content.attachment(id).unwrap(), b"\xe9\r\n");
}

#[test]
fn when_reading_encoded_mail_the_body_includes_its_decoded_subject() {
    let raw = b"Subject: =?UTF-8?B?RnJvaGVzIE5ldWVzIEphaHIsIEFsZXg=?=\r\n\r\nHello\r\n";

    let message = body(raw);

    assert_eq!(message["subject"], "Frohes Neues Jahr, Alex");
}

#[test]
fn a_large_base64_attachment_remains_downloadable() {
    let line = format!("{}\r\n", "A".repeat(76));
    let mut payload = line.repeat(438_596);
    payload.push_str(&"A".repeat(36));
    payload.push_str("AA==\r\n");
    let raw = format!("Content-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=large.bin\r\nContent-Transfer-Encoding: base64\r\n\r\n{payload}");

    let content = Content::parse(raw.as_bytes()).unwrap();

    assert_eq!(content.attachment(0).unwrap().len(), 25_000_000);
}
