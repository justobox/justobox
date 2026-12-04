use super::{AuthEvent, DeviceSession};
use crate::{database, mailbox::Error};

pub(super) fn device_sessions(token: &str) -> Result<Vec<DeviceSession>, Error> {
    let mut db = database::connect(database::Role::Runtime, database::Application::Devices)?;
    let rows = db.query("SELECT * FROM justobox.session_rows($1)", &[&token])?;
    rows.iter()
        .map(|row| {
            Ok(DeviceSession {
                id: row.try_get("id")?,
                current: row.try_get("is_current")?,
                method: row.try_get("method")?,
                browser: row.try_get("browser")?,
                ip: row.try_get("ip")?,
                created_at: row.try_get("created_at")?,
                last_seen: row.try_get("last_seen")?,
                expires_at: row.try_get("expires_at")?,
            })
        })
        .collect()
}

pub(super) fn auth_events(token: &str) -> Result<Vec<AuthEvent>, Error> {
    let mut db = database::connect(database::Role::Runtime, database::Application::Devices)?;
    let rows = db.query("SELECT * FROM justobox.auth_event_rows($1)", &[&token])?;
    rows.iter()
        .map(|row| {
            Ok(AuthEvent {
                event: row.try_get("event")?,
                occurred_at: row.try_get("occurred_at")?,
                browser: row.try_get("browser")?,
                ip: row.try_get("ip")?,
                method: row.try_get("method")?,
            })
        })
        .collect()
}
