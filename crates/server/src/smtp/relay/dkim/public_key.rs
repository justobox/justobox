// RFC 6376 appendix C and deployed verifiers use SubjectPublicKeyInfo.
// ring supplies PKCS#1; wrap that public data with rsaEncryption and NULL.
pub(super) fn spki(rsa: &[u8]) -> Vec<u8> {
    let mut bits = vec![0]; // DER BIT STRING has zero unused bits.
    bits.extend_from_slice(rsa);
    let mut fields = b"\x30\x0d\x06\x09\x2a\x86\x48\x86\xf7\x0d\x01\x01\x01\x05\x00".to_vec();
    fields.extend(der(0x03, &bits));
    der(0x30, &fields)
}

fn der(tag: u8, contents: &[u8]) -> Vec<u8> {
    // All callers wrap a validated 2048-4096 bit RSA public key (under 1 KiB).
    let length = u16::try_from(contents.len()).expect("bounded RSA public key");
    let mut encoded = vec![tag, 0x82];
    encoded.extend_from_slice(&length.to_be_bytes());
    encoded.extend_from_slice(contents);
    encoded
}
