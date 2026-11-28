use std::process::Command;

#[test]
fn storage_check_requires_an_explicit_bucket() {
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .arg("storage-check")
        .env_remove("JUSTOBOX_S3_BUCKET")
        .output()
        .expect("run storage check");
    assert!(!output.status.success());
    assert!(String::from_utf8_lossy(&output.stderr).contains("JUSTOBOX_S3_BUCKET"));
}

#[test]
fn storage_check_rejects_external_http_before_sending_credentials() {
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .arg("storage-check")
        .env("JUSTOBOX_S3_BUCKET", "justobox")
        .env("JUSTOBOX_S3_ENDPOINT", "http://s3.example.test:9000")
        .env("JUSTOBOX_S3_REGION", "us-east-1")
        .env("JUSTOBOX_S3_ACCESS_KEY", "test-key")
        .env("JUSTOBOX_S3_SECRET_KEY", "test-secret")
        .output()
        .expect("run storage check");
    assert!(!output.status.success());
    let error = String::from_utf8_lossy(&output.stderr);
    assert!(error.contains("must use HTTPS"));
    assert!(!error.contains("test-secret"));
}

#[test]
fn storage_check_accepts_an_empty_bucket_after_a_signed_request() {
    let listener = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
    let endpoint = format!("http://{}", listener.local_addr().unwrap());
    let server = std::thread::spawn(move || reply_to_bucket_listing(listener));
    let output = Command::new(env!("CARGO_BIN_EXE_justobox-server"))
        .arg("storage-check")
        .env("JUSTOBOX_S3_ENDPOINT", endpoint)
        .env("JUSTOBOX_S3_BUCKET", "justobox")
        .env("JUSTOBOX_S3_REGION", "us-east-1")
        .env("JUSTOBOX_S3_ACCESS_KEY", "test-key")
        .env("JUSTOBOX_S3_SECRET_KEY", "test-secret")
        .output()
        .expect("run storage check");
    assert!(
        output.status.success(),
        "{}",
        String::from_utf8_lossy(&output.stderr)
    );
    server.join().unwrap();
}

fn reply_to_bucket_listing(listener: std::net::TcpListener) {
    use std::io::{BufRead, BufReader, Write};
    let (mut connection, _) = listener.accept().unwrap();
    connection
        .set_read_timeout(Some(std::time::Duration::from_secs(5)))
        .unwrap();
    let request: Vec<_> = BufReader::new(&connection)
        .lines()
        .map(Result::unwrap)
        .take_while(|line| !line.is_empty())
        .collect();
    assert!(request[0].starts_with("GET /justobox?"));
    assert!(request[0].contains("max-keys=1"));
    assert!(request.iter().any(|line| {
        line.to_ascii_lowercase()
            .starts_with("authorization: aws4-hmac-sha256")
            && line.contains("Credential=test-key/")
    }));
    let body = "<ListBucketResult><Name>justobox</Name><KeyCount>0</KeyCount><IsTruncated>false</IsTruncated></ListBucketResult>";
    write!(
        connection,
        "HTTP/1.1 200 OK\r\nContent-Type: application/xml\r\nContent-Length: {}\r\n\r\n{body}",
        body.len()
    )
    .unwrap();
}
