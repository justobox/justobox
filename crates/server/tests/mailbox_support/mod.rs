use justobox_server::mailbox::{Mailbox, Store};
use postgres::{Client, Config, NoTls};
use std::env;

pub const MESSAGE: &[u8] = include_bytes!("message.eml");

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
        let password = std::fs::read(env::var("JUSTOBOX_DB_PASSWORD_FILE").unwrap()).unwrap();
        let client: Client = Config::new()
            .host("db")
            .dbname("justobox")
            .user("justobox_runtime")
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
