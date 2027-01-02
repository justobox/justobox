use crate::{configuration::Database, mailbox::Error};
use postgres::{Client, Config, NoTls};
use std::time::Duration;

const CONNECT_TIMEOUT: Duration = Duration::from_secs(2);

pub enum Role {
    Runtime,
    Migrator,
    OutboundWorker,
}

impl Role {
    fn as_str(&self) -> &'static str {
        match self {
            Self::Runtime => "justobox_runtime",
            Self::Migrator => "justobox_migrator",
            Self::OutboundWorker => "justobox_outbound_worker",
        }
    }
}

pub enum Application {
    AttachmentUpload,
    AccountInvites,
    Auth,
    BrowserAuth,
    BrowserSend,
    BrowserUndo,
    ComposeReadiness,
    Content,
    Devices,
    Http,
    Jmap,
    Login,
    Migrate,
    Outbound,
    OutboundCancel,
    RevokeSession,
    Sent,
    Session,
    Setup,
    Smtp,
    SmtpCheck,
    Submission,
    SubmissionAuth,
}

impl Application {
    fn as_str(&self) -> &'static str {
        match self {
            Self::AttachmentUpload => "justobox-attachment-upload",
            Self::AccountInvites => "justobox-account-invites",
            Self::Auth => "justobox-auth",
            Self::BrowserAuth => "justobox-browser-auth",
            Self::BrowserSend => "justobox-browser-send",
            Self::BrowserUndo => "justobox-browser-undo",
            Self::ComposeReadiness => "justobox-compose-readiness",
            Self::Content => "justobox-content",
            Self::Devices => "justobox-devices",
            Self::Http => "justobox-http",
            Self::Jmap => "justobox-jmap",
            Self::Login => "justobox-login",
            Self::Migrate => "justobox-migrate",
            Self::Outbound => "justobox-outbound",
            Self::OutboundCancel => "justobox-outbound-cancel",
            Self::RevokeSession => "justobox-revoke-session",
            Self::Sent => "justobox-sent",
            Self::Session => "justobox-session",
            Self::Setup => "justobox-setup",
            Self::Smtp => "justobox-smtp",
            Self::SmtpCheck => "justobox-smtp-check",
            Self::Submission => "justobox-submission",
            Self::SubmissionAuth => "justobox-submission-auth",
        }
    }
}

pub fn connect(role: Role, application: Application) -> Result<Client, Error> {
    let settings = Database::load()?;
    let mut config = Config::new();
    config
        .host(&settings.host)
        .port(settings.port)
        .dbname("justobox")
        .user(role.as_str())
        .password(settings.password()?)
        .application_name(application.as_str())
        .connect_timeout(CONNECT_TIMEOUT)
        .options("-c statement_timeout=2000 -c lock_timeout=2000 -c search_path=pg_catalog");
    Ok(config.connect(NoTls)?)
}
