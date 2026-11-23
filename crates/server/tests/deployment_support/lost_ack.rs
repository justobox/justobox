use super::{SmtpConversation, Stack};
use std::io::{BufRead, BufReader, Write};
use std::net::{TcpListener, TcpStream};
use std::time::Duration;

pub fn lose_acknowledgement(stack: &Stack, message: &[u8]) {
    let mut upstream = SmtpConversation::connect(stack);
    let listener = TcpListener::bind(("127.0.0.1", 0)).unwrap();
    let port = listener.local_addr().unwrap().port();
    let relay = std::thread::spawn(move || {
        let (mut downstream, _) = listener.accept().unwrap();
        downstream
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        downstream
            .set_write_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        downstream.write_all(&upstream.greeting).unwrap();
        relay_until_data(&mut downstream, &mut upstream)
    });
    let mut sender = SmtpConversation::at(port);
    assert!(sender.envelope(b"smtp@example.test").starts_with(b"250"));
    sender.begin_data();
    sender.finish_data(message);
    assert!(sender.reply_after_injected_disconnect().is_empty());
    assert!(relay.join().unwrap().starts_with(b"250"));
}

fn relay_until_data(downstream: &mut TcpStream, upstream: &mut SmtpConversation) -> Vec<u8> {
    let mut reader = BufReader::new(downstream.try_clone().unwrap());
    loop {
        let mut line = Vec::new();
        assert_ne!(reader.read_until(b'\n', &mut line).unwrap(), 0);
        upstream.socket.write_all(&line).unwrap();
        downstream.write_all(&upstream.reply()).unwrap();
        if line == b"DATA\r\n" {
            return hold_data_reply(reader, upstream);
        }
    }
}

fn hold_data_reply(mut reader: BufReader<TcpStream>, upstream: &mut SmtpConversation) -> Vec<u8> {
    loop {
        let mut line = Vec::new();
        assert_ne!(reader.read_until(b'\n', &mut line).unwrap(), 0);
        upstream.socket.write_all(&line).unwrap();
        if line == b".\r\n" {
            return upstream.reply();
        }
    }
}
