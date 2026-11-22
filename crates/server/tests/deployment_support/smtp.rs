use super::Stack;
use std::io::{BufRead, BufReader, Read, Write};
use std::net::TcpStream;
use std::time::{Duration, Instant};

pub struct SmtpConversation {
    pub socket: TcpStream,
    reader: BufReader<TcpStream>,
    pub greeting: Vec<u8>,
}

impl SmtpConversation {
    pub fn connect(stack: &Stack) -> Self {
        Self::at(stack.port("smtp", "2525"))
    }

    pub fn at(port: u16) -> Self {
        let socket = TcpStream::connect(("127.0.0.1", port)).unwrap();
        socket
            .set_read_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        socket
            .set_write_timeout(Some(Duration::from_secs(20)))
            .unwrap();
        let reader = BufReader::new(socket.try_clone().unwrap());
        let mut conversation = Self {
            socket,
            reader,
            greeting: Vec::new(),
        };
        conversation.greeting = conversation.reply();
        conversation
    }

    pub fn reply(&mut self) -> Vec<u8> {
        let mut response = Vec::new();
        loop {
            let mut line = Vec::new();
            (&mut self.reader)
                .take(2048)
                .read_until(b'\n', &mut line)
                .unwrap();
            let continued = line.get(3) == Some(&b'-');
            response.extend_from_slice(&line);
            if !continued {
                return response;
            }
        }
    }

    pub fn command(&mut self, bytes: &[u8]) -> Vec<u8> {
        self.socket.write_all(bytes).unwrap();
        self.socket.write_all(b"\r\n").unwrap();
        self.reply()
    }

    pub fn envelope(&mut self, recipient: &[u8]) -> Vec<u8> {
        assert!(self.command(b"EHLO client.test").starts_with(b"250"));
        assert!(self
            .command(b"MAIL FROM:<sender@example.test>")
            .starts_with(b"250"));
        self.command(&[b"RCPT TO:<", recipient, b">"].concat())
    }

    pub fn begin_data(&mut self) {
        assert!(self.command(b"DATA").starts_with(b"354"));
    }

    pub fn finish_data(&mut self, message: &[u8]) {
        for line in message.split_inclusive(|byte| *byte == b'\n') {
            if line.starts_with(b".") {
                self.socket.write_all(b".").unwrap();
            }
            self.socket.write_all(line).unwrap();
        }
        self.socket.write_all(b".\r\n").unwrap();
    }

    pub fn send(&mut self, message: &[u8]) -> Vec<u8> {
        self.begin_data();
        self.finish_data(message);
        self.reply()
    }
}

pub struct SmtpMailbox {
    pub stack: Stack,
    pub message: Vec<u8>,
}

impl SmtpMailbox {
    pub fn given() -> Self {
        let stack = Stack::start();
        stack.sql("INSERT INTO julim.accounts VALUES (3,1,'smtp@example.test',true),(3,2,'disabled-smtp@example.test',false),(4,1,'other-smtp@example.test',true)");
        Self {
            stack,
            message: include_bytes!("smtp-message.eml").to_vec(),
        }
    }

    pub fn conversation(&self) -> SmtpConversation {
        SmtpConversation::connect(&self.stack)
    }

    pub fn copies(&self, tenant: i64, account: i64) -> usize {
        let hex: String = self
            .message
            .iter()
            .map(|byte| format!("{byte:02x}"))
            .collect();
        self.stack.sql(&format!("SET ROLE julim_runtime; SET julim.tenant_id='{tenant}'; SET julim.account_id='{account}'; SELECT count(*) FROM julim.messages WHERE raw_message=decode('{hex}','hex')"))
            .lines().last().unwrap().parse().unwrap()
    }

    pub fn delivered(&self) -> SmtpConversation {
        let mut conversation = self.conversation();
        assert!(conversation
            .envelope(b"smtp@example.test")
            .starts_with(b"250"));
        assert!(conversation.send(&self.message).starts_with(b"250"));
        conversation
    }

    pub fn wait_for_pending_insert(&self) {
        let deadline = Instant::now() + Duration::from_secs(5);
        loop {
            let count = self.stack.sql("SELECT count(*) FROM pg_stat_activity WHERE application_name='julim-smtp' AND wait_event='PgSleep'");
            if count.trim() != "0" {
                return;
            }
            assert!(
                Instant::now() < deadline,
                "SMTP did not reach uncommitted insert"
            );
            std::thread::sleep(Duration::from_millis(50));
        }
    }
}
