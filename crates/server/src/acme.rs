use crate::{
    http::{self, Request, Response},
    web_connection::Connection,
    Error,
};
use justobox_server::{configuration::Origin, workers};
use std::{fs, io::Read, net::TcpListener, path::PathBuf};

const CHALLENGE: &str = "/.well-known/acme-challenge/";
const MAX_RESPONSE_BYTES: u64 = 4096;

struct Config {
    origin: Origin,
    web_host: String,
    mail_host: String,
    root: PathBuf,
}

pub(crate) fn run() -> Result<(), Error> {
    let origin = Origin::load()?;
    let web_host = origin
        .as_str()
        .strip_prefix("https://")
        .ok_or("ACME requires an HTTPS browser origin")?
        .parse::<tungstenite::http::uri::Authority>()?
        .host()
        .to_owned();
    let config = Config {
        origin,
        web_host,
        mail_host: std::env::var("JUSTOBOX_ACME_MAIL_HOST")?,
        root: fs::canonicalize(
            std::env::var_os("JUSTOBOX_ACME_WEBROOT")
                .map_or_else(|| "/var/www/justobox-acme".into(), PathBuf::from),
        )?,
    };
    let bind = std::env::var("JUSTOBOX_ACME_BIND").unwrap_or_else(|_| "[::]:80".into());
    workers::serve(TcpListener::bind(bind)?, move |socket| {
        let mut stream = Connection::plain(socket);
        let result = http::read_headers(&mut stream).and_then(|head| http::parse(&head));
        let response = match result {
            Ok(request) => config.respond(&request),
            Err(_) => Response::text("400 Bad Request", "bad request\n"),
        };
        response.write(&mut stream);
    })?;
    Ok(())
}

impl Config {
    fn respond(&self, request: &Request) -> Response {
        let missing = || Response::text("404 Not Found", "not found\n");
        let Some(host) = request.fields.get("host") else {
            return missing();
        };
        let (host, port) = host.split_once(':').unwrap_or((host, "80"));
        let web = host.eq_ignore_ascii_case(&self.web_host);
        let mail = host.eq_ignore_ascii_case(&self.mail_host);
        if request.method != "GET" || port != "80" || !(web || mail) {
            return missing();
        }
        if let Some(token) = request.path.strip_prefix(CHALLENGE) {
            return [(web, "web"), (mail, "mail")]
                .into_iter()
                .filter(|(matches, _)| *matches)
                .find_map(|(_, name)| self.challenge(name, token))
                .unwrap_or_else(missing);
        }
        if request.path.bytes().all(|byte| (33..=126).contains(&byte)) {
            Response::redirect(format!("{}{}", self.origin.as_str(), request.path))
        } else {
            missing()
        }
    }

    fn challenge(&self, name: &str, token: &str) -> Option<Response> {
        if token.is_empty()
            || token.len() > 255
            || !token
                .bytes()
                .all(|byte| byte.is_ascii_alphanumeric() || b"-_".contains(&byte))
        {
            return None;
        }
        let file = self
            .root
            .join(name)
            .join(".well-known/acme-challenge")
            .join(token);
        if fs::canonicalize(&file).ok()? != file || !fs::symlink_metadata(&file).ok()?.is_file() {
            return None;
        }
        let mut body = String::new();
        fs::File::open(file)
            .ok()?
            .take(MAX_RESPONSE_BYTES + 1)
            .read_to_string(&mut body)
            .ok()?;
        (body.len() as u64 <= MAX_RESPONSE_BYTES).then(|| Response::text("200 OK", &body))
    }
}
