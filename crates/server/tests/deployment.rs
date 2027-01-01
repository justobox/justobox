//! Native application acceptance tests; every case owns disposable Compose resources.
#[path = "deployment_cases/auth.rs"]
mod auth;
#[path = "deployment_cases/browser.rs"]
mod browser;
#[path = "deployment_cases/browser_security.rs"]
mod browser_security;
#[path = "deployment_cases/events.rs"]
mod events;
#[path = "deployment_support/mod.rs"]
mod fixture;
#[path = "deployment_cases/jmap.rs"]
mod jmap;
#[path = "deployment_cases/mime.rs"]
mod mime;
#[path = "deployment_cases/outbound.rs"]
mod outbound;
#[path = "deployment_cases/recovery.rs"]
mod recovery;
#[path = "deployment_cases/smtp.rs"]
mod smtp;
#[path = "deployment_cases/submission.rs"]
mod submission;

#[path = "deployment_cases/setup.rs"]
mod setup;
#[path = "deployment_cases/startup.rs"]
mod startup;

#[path = "deployment_cases/compose.rs"]
mod compose;

#[path = "deployment_cases/sent.rs"]
mod sent;

#[path = "rustfs_support/mod.rs"]
mod rustfs_support;

#[path = "deployment_cases/attachments.rs"]
mod attachments;
