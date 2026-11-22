use julim_server::{auth::Identity, database, mailbox::Error};
use postgres::Client;

pub struct Snapshot {
    client: Client,
    pub state: String,
}

impl Snapshot {
    pub fn new(identity: &Identity) -> Result<Self, Error> {
        let mut client = database::connect("julim_runtime", "julim-jmap")?;
        client.batch_execute("BEGIN ISOLATION LEVEL REPEATABLE READ READ ONLY")?;
        client.query_one(
            "SELECT set_config('julim.tenant_id',$1,true), set_config('julim.account_id',$2,true)",
            &[&identity.tenant.to_string(), &identity.account.to_string()],
        )?;
        // Messages are immutable and append-only through the runtime role. Count sees
        // late commits even when their sequence identifiers precede earlier commits.
        let row = client.query_one("SELECT count(*) FROM julim.messages", &[])?;
        Ok(Self {
            client,
            state: row.get::<_, i64>(0).to_string(),
        })
    }

    pub fn page(&mut self, position: i64, limit: i64) -> Result<Vec<String>, Error> {
        Ok(self
            .client
            .query(
                "SELECT id FROM julim.messages ORDER BY id DESC LIMIT $1 OFFSET $2",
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
                "SELECT id,octet_length(raw_message) FROM julim.messages WHERE id = ANY($1)",
                &[&ids],
            )?
            .iter()
            .map(|row| (row.get::<_, i64>(0).to_string(), row.get(1)))
            .collect())
    }
}
