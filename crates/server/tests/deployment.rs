//! Native application acceptance tests; every case owns disposable Compose resources.
#[path = "deployment_cases/auth.rs"]
mod auth;
#[path = "deployment_support/mod.rs"]
mod fixture;
#[path = "deployment_cases/jmap.rs"]
mod jmap;
#[path = "deployment_cases/mime.rs"]
mod mime;
#[path = "deployment_cases/recovery.rs"]
mod recovery;
#[path = "deployment_cases/smtp.rs"]
mod smtp;
