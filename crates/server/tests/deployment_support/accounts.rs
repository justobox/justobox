use super::{http, HttpResponse, Stack};
use serde_json::{json, Value};

pub struct Accounts {
    pub stack: Stack,
}

impl Accounts {
    pub fn given() -> Self {
        Self::provision(Stack::start())
    }

    pub fn provision(stack: Stack) -> Self {
        stack.sql("INSERT INTO justobox.accounts (tenant_id, account_id, address, active) VALUES (1,1,'one@example.test',true),(1,2,'two@example.test',true),(2,1,'other@example.test',true)");
        Self { stack }
    }

    pub fn token(&self, tenant: i64, account: i64) -> String {
        // Randomness comes from PostgreSQL. Only the hash is persisted; SQL travels via stdin.
        let token = self.stack.sql("SELECT replace(gen_random_uuid()::text,'-','') || replace(gen_random_uuid()::text,'-','')").trim().to_string();
        self.stack.sql(&format!("INSERT INTO justobox.access_tokens (token_hash, tenant_id, account_id, expires_at, revoked) VALUES (sha256(convert_to('{token}','UTF8')),{tenant},{account},now()+interval '1 hour',false)"));
        token
    }

    pub fn change_token(&self, token: &str, assignment: &str) {
        self.stack.sql(&format!("UPDATE justobox.access_tokens SET {assignment} WHERE token_hash=sha256(convert_to('{token}','UTF8'))"));
    }

    pub fn active(&self, tenant: i64, account: i64, active: bool) {
        self.stack.sql(&format!("UPDATE justobox.accounts SET active={active} WHERE tenant_id={tenant} AND account_id={account}"));
    }

    pub fn identity(&self, token: Option<&str>) -> HttpResponse {
        http::request(&self.stack, "/account", token, None)
    }

    pub fn content(&self, path: &str, token: Option<&str>) -> HttpResponse {
        http::request(&self.stack, path, token, None)
    }

    pub fn download(&self, path: &str, token: Option<&str>) -> (u16, String, Vec<u8>) {
        http::download(&self.stack, path, token)
    }

    pub fn store_message(&self, bytes: &[u8]) -> String {
        let hex: String = bytes.iter().map(|byte| format!("{byte:02x}")).collect();
        self.stack.sql(&format!("INSERT INTO justobox.messages (tenant_id,account_id,raw_message) VALUES (1,1,decode('{hex}','hex')) RETURNING id"))
            .lines().next().unwrap().to_string()
    }

    pub fn exchange(&self, token: Option<&str>, calls: Value) -> HttpResponse {
        let request = json!({"using":["urn:ietf:params:jmap:core","urn:ietf:params:jmap:mail"], "methodCalls":calls});
        http::request(&self.stack, "/jmap", token, Some(&request.to_string()))
    }

    pub fn invoke(&self, token: &str, name: &str, args: Value) -> Value {
        self.exchange(Some(token), json!([[name, args, "read"]]))
            .json()["methodResponses"][0]
            .clone()
    }

    pub fn query(&self, token: &str, args: Value) -> Value {
        self.invoke(token, "Email/query", args)[1].clone()
    }

    pub fn get(&self, token: &str, ids: Value) -> Value {
        self.invoke(
            token,
            "Email/get",
            json!({"accountId":"1","ids":ids,"properties":["id","size","mailboxIds"]}),
        )[1]
        .clone()
    }

    pub fn given_mail() -> Self {
        let fixture = Self::given();
        fixture.stack.sql("INSERT INTO justobox.messages (tenant_id,account_id,raw_message) SELECT 1,1,convert_to('Subject: local mail','UTF8') FROM generate_series(1,105); INSERT INTO justobox.messages (tenant_id,account_id,raw_message) VALUES (1,2,'other account'),(2,1,'other tenant')");
        fixture
    }

    pub fn wire(&self, token: &str, content: &[u8]) -> HttpResponse {
        let mut bytes =
            format!("POST /jmap HTTP/1.1\r\nAuthorization: Bearer {token}\r\n").into_bytes();
        bytes.extend_from_slice(content);
        http::wire(&self.stack, &bytes)
    }
}
