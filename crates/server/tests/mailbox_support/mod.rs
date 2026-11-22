use julim_server::mailbox::{Mailbox, Store};
use postgres::{Client, Config, NoTls};
use std::env;

pub const MESSAGE: &[u8] = b"From: sender@example.test\r\nTo: inbox@example.test\r\nMIME-Version: 1.0\r\nContent-Type: multipart/mixed; boundary=part\r\n\r\n--part\r\nContent-Type: text/plain\r\n\r\nHello\r\n--part\r\nContent-Type: application/octet-stream\r\nContent-Disposition: attachment; filename=sample.bin\r\nContent-Transfer-Encoding: base64\r\n\r\nAP8NCg==\r\n--part--\r\n";

pub struct MailboxFixture {
    pub store: Store,
    account: i64,
}

impl MailboxFixture {
    pub fn given_accounts(account: i64) -> Self {
        Self {
            store: Self::connect(),
            account,
        }
    }

    fn connect() -> Store {
        let password = std::fs::read(env::var("JULIM_DB_PASSWORD_FILE").unwrap()).unwrap();
        let client: Client = Config::new()
            .host("db")
            .dbname("julim")
            .user("julim_runtime")
            .password(password)
            .options("-c statement_timeout=2000 -c search_path=pg_catalog")
            .connect(NoTls)
            .unwrap();
        Store::new(client)
    }

    pub fn reconnect(&self) -> Store {
        Self::connect()
    }

    pub fn owner(&self) -> Mailbox {
        Mailbox::new(1, self.account)
    }

    pub fn address(&self) -> String {
        format!("account{}@example.test", self.account)
    }

    pub fn deliver(&mut self, bytes: &[u8]) -> i64 {
        self.store.accept(&[self.address()], bytes).unwrap()[0]
    }
}
