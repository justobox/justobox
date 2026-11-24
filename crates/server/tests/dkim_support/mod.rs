use base64::{engine::general_purpose::STANDARD, Engine};
use std::collections::HashMap;

// Independent verifier of received wire bytes. No production canonicalization.
pub fn verifies(message: &[u8], record: &str) -> bool {
    let text = std::str::from_utf8(message).unwrap();
    let (head, body) = text.split_once("\r\n\r\n").unwrap();
    let headers = fields(head);
    let signature = &headers[0];
    let tags = tags(signature);
    let canonical_body = format!("{}\r\n", body.trim_end_matches("\r\n"));
    if tags["bh"]
        != STANDARD
            .encode(ring::digest::digest(&ring::digest::SHA256, canonical_body.as_bytes()).as_ref())
    {
        return false;
    }
    let mut remaining = headers[1..].to_vec();
    let mut input = String::new();
    for name in tags["h"].split(':') {
        if let Some(index) = remaining
            .iter()
            .rposition(|field| field.split_once(':').unwrap().0.eq_ignore_ascii_case(name))
        {
            input.push_str(&canonical(&remaining.remove(index)));
            input.push_str("\r\n");
        }
    }
    let unsigned = format!("{}b=", signature.rsplit_once("b=").unwrap().0);
    input.push_str(&canonical(&unsigned));
    let proof = STANDARD.decode(&tags["b"]).unwrap();
    ring::signature::UnparsedPublicKey::new(
        &ring::signature::RSA_PKCS1_2048_8192_SHA256,
        public(record),
    )
    .verify(input.as_bytes(), &proof)
    .is_ok()
}

fn public(record: &str) -> Vec<u8> {
    let value = record
        .lines()
        .filter_map(|line| {
            line.trim()
                .strip_prefix('"')
                .and_then(|s| s.strip_suffix('"'))
        })
        .collect::<String>();
    let public = STANDARD.decode(value.split_once("p=").unwrap().1).unwrap();
    rsa_key(&public).to_vec()
}

fn rsa_key(spki: &[u8]) -> &[u8] {
    let (fields, rest) = value(spki, 0x30);
    assert!(rest.is_empty());
    let (algorithm, bits) = value(fields, 0x30);
    assert_eq!(
        algorithm,
        b"\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01\x05\x00"
    );
    let (key, rest) = value(bits, 0x03);
    assert!(rest.is_empty());
    assert_eq!(key[0], 0);
    &key[1..]
}

fn value(encoded: &[u8], tag: u8) -> (&[u8], &[u8]) {
    assert_eq!(encoded[0], tag);
    let (length, offset) = match encoded[1] {
        0..=127 => (usize::from(encoded[1]), 2),
        0x81 => (usize::from(encoded[2]), 3),
        0x82 => (usize::from(u16::from_be_bytes([encoded[2], encoded[3]])), 4),
        _ => panic!("unsupported public key DER length"),
    };
    (
        &encoded[offset..offset + length],
        &encoded[offset + length..],
    )
}

fn tags(signature: &str) -> HashMap<String, String> {
    signature
        .split_once(':')
        .unwrap()
        .1
        .split(';')
        .filter_map(|tag| tag.trim().split_once('='))
        .map(|(k, v)| {
            (
                k.trim().to_string(),
                v.split_whitespace().collect::<String>(),
            )
        })
        .collect()
}

fn fields(head: &str) -> Vec<String> {
    let mut headers: Vec<String> = Vec::new();
    for line in head.split("\r\n") {
        if line.starts_with([' ', '\t']) {
            headers.last_mut().unwrap().push_str(&format!("\r\n{line}"));
        } else {
            headers.push(line.into());
        }
    }
    headers
}

fn canonical(field: &str) -> String {
    let (name, value) = field.split_once(':').unwrap();
    format!(
        "{}:{}",
        name.to_lowercase(),
        value.split_whitespace().collect::<Vec<_>>().join(" ")
    )
}
