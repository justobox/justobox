#![forbid(unsafe_code)]

use justobox_server::{browser_auth, configuration, database, smtp, workers};
use std::env;
use std::net::TcpListener;
mod account_invites;
mod acme;
mod app_passwords;
mod attachment_upload;
mod browser;
mod compose;
mod content;
mod events;
mod http;
mod jmap;
mod mail_folders;
mod setup;
mod web_connection;

const SCHEMA_VERSION: i32 = 25;

type Error = Box<dyn std::error::Error + Send + Sync>;

fn migrate() -> Result<(), Error> {
    let mut db = database::connect(database::Role::Migrator, database::Application::Migrate)?;
    let mut transaction = db.transaction()?;
    apply_schema(&mut transaction)?;
    transaction.execute(
        "INSERT INTO justobox.outbound_policy(undo_seconds,sent_retention_days) VALUES($1,$2)
         ON CONFLICT(singleton) DO NOTHING",
        &[
            &configuration::SEND_UNDO_SECONDS,
            &configuration::SENT_RETENTION_DAYS,
        ],
    )?;
    transaction.commit()?;
    setup::announce(&mut db)
}

fn apply_schema(transaction: &mut postgres::Transaction<'_>) -> Result<(), Error> {
    transaction.batch_execute(include_str!("../../../migrations/001_foundation.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/002_mailbox.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/003_authentication.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/004_browser_sessions.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/005_submission.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/006_outbound.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/007_relay_scheduling.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/008_first_run_setup.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/009_admin_reset.sql"))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/010_browser_submission.sql"
    ))?;
    transaction.batch_execute(include_str!("../../../migrations/011_sent.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/012_login_retries.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/013_browser_undo.sql"))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/014_outbound_worker_activity.sql"
    ))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/015_browser_history_rows.sql"
    ))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/016_account_address_validation.sql"
    ))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/017_sent_recipient_roles.sql"
    ))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/018_browser_mail_folders.sql"
    ))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/019_shared_outbound_worker.sql"
    ))?;
    apply_current_schema(transaction)
}

fn apply_current_schema(transaction: &mut postgres::Transaction<'_>) -> Result<(), Error> {
    transaction.batch_execute(include_str!("../../../migrations/020_account_invites.sql"))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/021_attachment_uploads.sql"
    ))?;
    transaction.batch_execute(include_str!("../../../migrations/022_message_objects.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/023_inbound_spam.sql"))?;
    transaction.batch_execute(include_str!("../../../migrations/024_mail_actions.sql"))?;
    transaction.batch_execute(include_str!(
        "../../../migrations/025_mail_app_passwords.sql"
    ))?;
    Ok(())
}

fn ready() -> bool {
    let Ok(mut db) = database::connect(database::Role::Runtime, database::Application::Http) else {
        return false;
    };
    let Ok(row) = db.query_one(
        "SELECT version, current_user::text FROM justobox.schema_version WHERE version = $1 AND (SELECT count(*) FROM justobox.schema_version WHERE version BETWEEN 3 AND $1) = $1 - 2",
        &[&SCHEMA_VERSION],
    ) else {
        return false;
    };
    row.get::<_, i32>(0) == SCHEMA_VERSION && row.get::<_, String>(1) == "justobox_runtime"
}

fn password_hash() -> Result<(), Error> {
    use std::io::Read;
    let mut password = Vec::new();
    std::io::stdin().take(1025).read_to_end(&mut password)?;
    println!("{}", browser_auth::hash_password(&password)?);
    Ok(())
}

fn run() -> Result<(), Error> {
    let mut args = env::args().skip(1);
    match args.next().as_deref() {
        None => serve_http(),
        Some("migrate") => migrate(),
        Some("setup-link") => setup_link(args.next()),
        Some("password-hash") => password_hash(),
        Some("acme-http") => acme::run(),
        Some("smtp") => smtp::run(),
        Some("submission") => smtp::run_submission(),
        Some("certificate-install") => smtp::certificates::install(),
        Some("certificate-status") => smtp::certificates::status::report(),
        Some("outbound") => smtp::relay::run(false),
        Some("outbound-once") => smtp::relay::run(true),
        Some("outbound-direct-shared-check") => smtp::relay::check_shared_direct(),
        Some("outbound-direct-shared") => smtp::relay::run_shared_direct(false),
        Some("outbound-direct-shared-once") => smtp::relay::run_shared_direct(true),
        Some("outbound-direct") => smtp::relay::run_direct(false),
        Some("outbound-direct-once") => smtp::relay::run_direct(true),
        Some("send-direct") => send_direct(args),
        Some("outbound-cancel") => {
            smtp::relay::cancel(args.next().ok_or("queue ID required")?.parse()?)
        }
        Some("dkim-record") => smtp::relay::dkim::record(args.next()),
        Some("dkim-prepare") => smtp::relay::dkim::cli::prepare(&selector(args)),
        Some("dkim-check") => smtp::relay::dkim::dns::check(args.next()),
        Some("dkim-activate") => smtp::relay::dkim::cli::activate(&selector(args)),
        Some("dkim-retire") => smtp::relay::dkim::cli::retire(&selector(args)),
        Some("dkim-status") => smtp::relay::dkim::cli::status(),
        Some("mx-check") => smtp::mx::check(&args.next().ok_or("recipient domain required")?),
        Some("storage-check") => storage_check(),
        Some("smtp-check") => smtp::check(),
        Some("check") => ready().then_some(()).ok_or_else(|| "unavailable".into()),
        Some(_) => Err("unknown command".into()),
    }
}

fn setup_link(option: Option<String>) -> Result<(), Error> {
    let mut db = database::connect(database::Role::Migrator, database::Application::Setup)?;
    match option.as_deref() {
        None => setup::announce(&mut db),
        Some("--reset") => setup::announce_reset(&mut db),
        Some(_) => Err("unknown command".into()),
    }
}

fn selector(mut args: impl Iterator<Item = String>) -> String {
    args.next().unwrap_or_default()
}

fn send_direct(args: impl Iterator<Item = String>) -> Result<(), Error> {
    if let Err(message) = smtp::relay::one_shot::run(args) {
        eprintln!("justobox: {message}");
        std::process::exit(1);
    }
    Ok(())
}

fn storage_check() -> Result<(), Error> {
    if let Err(error) = justobox_server::storage::check() {
        eprintln!("justobox: {error}");
        std::process::exit(1);
    }
    Ok(())
}

fn serve_http() -> Result<(), Error> {
    // Fail fast for missing credentials, while allowing the database to be offline.
    configuration::Database::load()?.password()?;
    let settings = configuration::Http::load()?;
    if let Err(error) = configuration::outbound_domain() {
        eprintln!("justobox: browser external queue disabled: {error}");
    }
    let assets = load_web_assets()?;
    let certificates = if configuration::https_enabled()? {
        if !settings.origin.is_secure() {
            return Err("HTTPS listener requires an HTTPS browser origin".into());
        }
        Some(smtp::certificates::Source::load()?)
    } else {
        None
    };
    let listener = TcpListener::bind(&settings.bind)?;
    announce_startup(&settings);
    events::initialize();
    justobox_server::attachments::start_maintenance()?;
    workers::serve(listener, move |stream| {
        let connection = match &certificates {
            Some(source) => source
                .snapshot()
                .and_then(|config| web_connection::Connection::tls(stream, config).ok()),
            None => Some(web_connection::Connection::plain(stream)),
        };
        if let Some(connection) = connection {
            http::handle(connection, &settings.origin, &assets);
        }
    })?;
    Ok(())
}

fn load_web_assets() -> Result<justobox_server::web_assets::Assets, Error> {
    let web = configuration::Web::load()?;
    // The published folder is the single asset source; startup exits when it is absent.
    justobox_server::web_assets::load(&web.dir).map_err(|error| {
        eprintln!("justobox-http: {error}");
        error
    })
}

fn announce_startup(settings: &configuration::Http) {
    println!(
        "justobox-http listening on {} (browser origin {})",
        settings.bind,
        settings.origin.as_str()
    );
    // Startup tolerates an offline database; the health check reports readiness.
    if let Ok(mut db) = database::connect(database::Role::Runtime, database::Application::Http) {
        // First-run registration stays possible only while no account exists; operator
        // provisioning of any account closes it permanently.
        let account_exists = db
            .query_one("SELECT EXISTS (SELECT 1 FROM justobox.accounts)", &[])
            .map(|row| row.get::<_, bool>(0))
            .unwrap_or(true);
        if !account_exists && settings.origin.allows_setup() {
            println!(
                "First-run setup pending; the setup link is printed by the migration command \
                 (docker compose logs migrate)."
            );
        }
    }
}

fn main() {
    if run().is_err() {
        // Connection errors can contain credentials or infrastructure details.
        eprintln!("justobox: operation failed; check configuration and database availability");
        std::process::exit(1);
    }
}
