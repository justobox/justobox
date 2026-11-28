use crate::mailbox::Error;
use postgres::{Client, Config, NoTls};
use std::{env, time::Duration};

pub fn connect(role: &str, application: &str) -> Result<Client, Error> {
    let password = std::fs::read(env::var("JUSTOBOX_DB_PASSWORD_FILE")?)?;
    if password.is_empty() || password.len() > 1024 {
        return Err("invalid secret length".into());
    }
    let mut config = Config::new();
    config
        .host(&env::var("JUSTOBOX_DB_HOST").unwrap_or_else(|_| "db".into()))
        .port(
            env::var("JUSTOBOX_DB_PORT")
                .unwrap_or_else(|_| "5432".into())
                .parse()?,
        )
        .dbname("justobox")
        .user(role)
        .password(password)
        .application_name(application)
        .connect_timeout(Duration::from_secs(2))
        .options("-c statement_timeout=2000 -c lock_timeout=2000 -c search_path=pg_catalog");
    Ok(config.connect(NoTls)?)
}
