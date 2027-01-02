use justobox_server::{auth::Identity, database, mailbox::Error};
use postgres::Client;

pub struct Snapshot {
    client: Client,
    pub state: String,
}

impl Snapshot {
    pub fn new(identity: &Identity) -> Result<Self, Error> {
        let mut client = database::connect(database::Role::Runtime, database::Application::Jmap)?;
        client.batch_execute("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")?;
        client.query_one(
            "SELECT set_config('justobox.tenant_id',$1,true), set_config('justobox.account_id',$2,true)",
            &[&identity.tenant.to_string(), &identity.account.to_string()],
        )?;
        // Message contents are immutable across storage transitions. Count sees
        // late commits even when their sequence identifiers precede earlier commits.
        let row = client.query_one("SELECT count(*) FROM justobox.messages", &[])?;
        Ok(Self {
            client,
            state: row.get::<_, i64>(0).to_string(),
        })
    }

    pub fn page(&mut self, position: i64, limit: i64) -> Result<Vec<String>, Error> {
        Ok(self
            .client
            .query(
                "SELECT id FROM justobox.messages ORDER BY id DESC LIMIT $1 OFFSET $2",
                &[&limit, &position],
            )?
            .iter()
            .map(|row| row.get::<_, i64>(0).to_string())
            .collect())
    }

    pub fn sizes(&mut self, ids: &[i64]) -> Result<Vec<(String, i32)>, Error> {
        Ok(self
            .client
            .query(
                "SELECT id,coalesce(object_size, octet_length(raw_message)) FROM justobox.messages WHERE id = ANY($1)",
                &[&ids],
            )?
            .iter()
            .map(|row| (row.get::<_, i64>(0).to_string(), row.get(1)))
            .collect())
    }
}
