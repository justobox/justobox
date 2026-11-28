use crate::{configuration::Database, mailbox::Error};
use postgres::{Client, Config, NoTls};
use std::time::Duration;

pub fn connect(role: &str, application: &str) -> Result<Client, Error> {
    let settings = Database::load()?;
    let mut config = Config::new();
    config
        .host(&settings.host)
        .port(settings.port)
        .dbname("justobox")
        .user(role)
        .password(settings.password()?)
        .application_name(application)
        .connect_timeout(Duration::from_secs(2))
        .options("-c statement_timeout=2000 -c lock_timeout=2000 -c search_path=pg_catalog");
    Ok(config.connect(NoTls)?)
}
