use super::{password, Browser, SmtpConversation};
use serde_json::{json, Value};
use std::{
    io::{BufRead, BufReader, Write},
    process::{Command, Stdio},
};

pub fn exercise_ui(browser: &mut Browser) {
    browser.accounts.stack.enable_browser();
    deliver(browser, include_bytes!("../ui-message.eml"));
    let mut child = Command::new("node")
        .arg(browser.accounts.stack.root.join("tests/ui/inbox.mjs"))
        .stdin(Stdio::piped())
        .stdout(Stdio::piped())
        .stderr(Stdio::inherit())
        .spawn()
        .expect("Node and pinned Playwright are required for UI acceptance");
    let mut input = child.stdin.take().unwrap();
    writeln!(
        input,
        "{}",
        json!({"url":browser.accounts.stack.browser_origin(),"password":password()})
    )
    .unwrap();
    let mut passed = false;
    for line in BufReader::new(child.stdout.take().unwrap()).lines() {
        let event: Value = serde_json::from_str(&line.unwrap()).expect("UI runner protocol");
        match event["action"].as_str() {
            Some("deliver") => {
                deliver(
                    browser,
                    b"Subject: live mail\r\n\r\nDelivered during reconnect\r\n",
                );
                writeln!(input, "{{\"delivered\":true}}").unwrap();
            }
            Some("passed") => passed = true,
            _ => panic!("unknown UI runner action"),
        }
    }
    assert!(
        child.wait().unwrap().success() && passed,
        "Playwright acceptance failed"
    );
}

fn deliver(browser: &Browser, message: &[u8]) {
    let mut smtp = SmtpConversation::connect(&browser.accounts.stack);
    assert!(smtp.envelope(b"one@example.test").starts_with(b"250"));
    assert!(smtp.send(message).starts_with(b"250"));
}
