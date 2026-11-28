//! Startup loading for the browser assets published by scripts/export-web.mts.

use crate::mailbox::Error;
use serde::Deserialize;
use std::{fs, io::Read, path::Path};

const MANIFEST: &str = "manifest.json";
const MAX_MANIFEST_BYTES: u64 = 64 * 1024;
const MAX_ASSET_BYTES: u64 = 1024 * 1024;
const MAX_ENTRIES: usize = 64;

#[derive(Debug)]
pub struct Asset {
    pub url: String,
    pub content_type: String,
    pub body: String,
}

/// The browser assets of a deployment, loaded once from the published folder.
#[derive(Debug)]
pub struct Assets(Vec<Asset>);

impl Assets {
    pub fn find(&self, url: &str) -> Option<&Asset> {
        self.0.iter().find(|asset| asset.url == url)
    }
}

pub fn load(dir: &Path) -> Result<Assets, Error> {
    let root = fs::canonicalize(dir).map_err(|_| {
        if dir.exists() {
            folder_unreadable(dir)
        } else {
            export_hint(dir)
        }
    })?;
    let manifest = read_manifest(&root)?;
    if manifest.assets.len() > MAX_ENTRIES {
        return Err(format!("{MANIFEST} in {} lists too many assets", dir.display()).into());
    }
    let mut seen = Vec::with_capacity(manifest.assets.len());
    let assets = manifest
        .assets
        .into_iter()
        .map(|entry| entry.load(&root, &mut seen))
        .collect::<Result<Vec<_>, _>>()?;
    Ok(Assets(assets))
}

fn export_hint(dir: &Path) -> Error {
    format!(
        "web assets are missing at {}: publish them with node scripts/export-web.mjs, \
         or point JUSTOBOX_WEB_DIR at an exported web folder",
        dir.display()
    )
    .into()
}

fn folder_unreadable(dir: &Path) -> Error {
    format!(
        "web folder at {} is unreadable: check its permissions",
        dir.display()
    )
    .into()
}

fn missing_file(dir: &Path, file: &str) -> Error {
    format!(
        "web asset {file} listed in {MANIFEST} is missing from {}: rerun node scripts/export-web.mjs",
        dir.display()
    )
    .into()
}

fn read_manifest(dir: &Path) -> Result<Manifest, Error> {
    let path = dir.join(MANIFEST);
    let bytes = read_bounded(&path, MAX_MANIFEST_BYTES).map_err(|_| {
        if path.exists() {
            format!(
                "{MANIFEST} at {} is unreadable: check its permissions",
                path.display()
            )
            .into()
        } else {
            export_hint(dir)
        }
    })?;
    serde_json::from_slice(&bytes)
        .map_err(|error| format!("invalid {MANIFEST} in {}: {error}", dir.display()).into())
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Manifest {
    assets: Vec<Entry>,
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Entry {
    url: String,
    file: String,
    content_type: String,
}

impl Entry {
    fn load(self, dir: &Path, seen: &mut Vec<String>) -> Result<Asset, Error> {
        if seen.contains(&self.url) {
            return Err(format!(
                "invalid {MANIFEST} in {}: duplicate URL {}",
                dir.display(),
                self.url
            )
            .into());
        }
        self.validate(dir)?;
        seen.push(self.url.clone());
        // Contain the read structurally: even a manifest whose file passes
        // lexical validation cannot serve a symlink or drive-prefixed target
        // outside the canonicalized web folder.
        let path =
            fs::canonicalize(dir.join(&self.file)).map_err(|_| missing_file(dir, &self.file))?;
        if !path.starts_with(dir) {
            return Err(format!(
                "invalid {MANIFEST} in {}: {} escapes the web folder",
                dir.display(),
                self.file
            )
            .into());
        }
        let body = self.read(dir, &path)?;
        Ok(Asset {
            url: self.url,
            content_type: self.content_type,
            body,
        })
    }

    /// Reads one published file, distinguishing a genuinely missing asset
    /// from one the server cannot read and from one over the size budget.
    fn read(&self, dir: &Path, path: &Path) -> Result<String, Error> {
        match read_bounded(path, MAX_ASSET_BYTES) {
            Ok(bytes) => String::from_utf8(bytes)
                .map_err(|_| format!("web asset {} is not valid UTF-8", self.file).into()),
            Err(error)
                if path
                    .metadata()
                    .is_ok_and(|meta| meta.len() > MAX_ASSET_BYTES) =>
            {
                Err(error)
            }
            Err(_) if path.exists() => Err(format!(
                "web asset {} at {} is unreadable: check its permissions",
                self.file,
                path.display()
            )
            .into()),
            Err(_) => Err(missing_file(dir, &self.file)),
        }
    }

    fn validate(&self, dir: &Path) -> Result<(), Error> {
        let reason = if !valid_url(&self.url) {
            Some("an invalid URL".to_string())
        } else if !valid_file(&self.file) {
            Some(format!("an unsafe file path ({})", self.file))
        } else if !valid_content_type(&self.content_type) {
            Some("an invalid content type".to_string())
        } else {
            None
        };
        match reason {
            Some(reason) => {
                Err(format!("invalid {MANIFEST} in {}: {reason}", dir.display()).into())
            }
            None => Ok(()),
        }
    }
}

fn valid_url(url: &str) -> bool {
    url.starts_with('/') && url.len() <= 128 && url.is_ascii() && !url.contains(['?', '#', '\\'])
}

fn valid_file(file: &str) -> bool {
    // ':' also blocks Windows drive-prefixed names, which Path::join would
    // treat as replacing the web folder entirely.
    file.len() <= 128
        && file.is_ascii()
        && !file.contains(':')
        && !file.starts_with('/')
        && !file.contains('\\')
        && !file
            .split('/')
            .any(|part| part.is_empty() || part == "." || part == "..")
}

fn valid_content_type(content_type: &str) -> bool {
    !content_type.is_empty()
        && content_type.len() <= 64
        && content_type.is_ascii()
        && !content_type.chars().any(char::is_control)
}

fn read_bounded(path: &Path, limit: u64) -> Result<Vec<u8>, Error> {
    let mut bytes = Vec::new();
    fs::File::open(path)?
        .take(limit + 1)
        .read_to_end(&mut bytes)?;
    if bytes.len() as u64 > limit {
        return Err(format!("{} is too large to load", path.display()).into());
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;
    use std::sync::atomic::{AtomicU64, Ordering};

    static NEXT: AtomicU64 = AtomicU64::new(0);

    struct WebDir(PathBuf);

    impl WebDir {
        fn new(files: &[(&str, &str)]) -> Self {
            let dir = std::env::temp_dir().join(format!(
                "justobox-web-assets-{}-{}",
                std::process::id(),
                NEXT.fetch_add(1, Ordering::Relaxed)
            ));
            std::fs::create_dir_all(&dir).unwrap();
            for (name, body) in files {
                let path = dir.join(name);
                std::fs::create_dir_all(path.parent().unwrap()).unwrap();
                std::fs::write(path, body).unwrap();
            }
            Self(dir)
        }

        fn path(&self) -> &Path {
            &self.0
        }
    }

    impl Drop for WebDir {
        fn drop(&mut self) {
            let _ = std::fs::remove_dir_all(&self.0);
        }
    }

    fn manifest(entries: &str) -> String {
        format!("{{\"assets\":[{entries}]}}")
    }

    fn entry(url: &str, file: &str, content_type: &str) -> String {
        format!("{{\"url\":\"{url}\",\"file\":\"{file}\",\"contentType\":\"{content_type}\"}}")
    }

    #[test]
    fn a_published_web_folder_serves_each_manifest_asset_by_url() {
        let web = WebDir::new(&[
            (
                "manifest.json",
                &manifest(&format!(
                    "{},{}",
                    entry("/", "index.html", "text/html; charset=utf-8"),
                    entry("/assets/inbox.css", "inbox.css", "text/css; charset=utf-8"),
                )),
            ),
            ("index.html", "<html>inbox</html>"),
            ("inbox.css", "body{}"),
        ]);
        let assets = load(web.path()).unwrap();
        let index = assets.find("/").unwrap();
        assert_eq!(index.body, "<html>inbox</html>");
        assert_eq!(index.content_type, "text/html; charset=utf-8");
        let css = assets.find("/assets/inbox.css").unwrap();
        assert_eq!(css.body, "body{}");
        assert_eq!(css.content_type, "text/css; charset=utf-8");
        assert!(assets.find("/assets/missing.js").is_none());
    }

    #[test]
    fn a_missing_web_folder_is_reported_with_the_export_command() {
        let missing = std::env::temp_dir().join("justobox-web-assets-absent");
        let error = load(&missing).unwrap_err().to_string();
        assert!(
            error.contains("scripts/export-web.mjs"),
            "the error should name the export command: {error}"
        );
        assert!(
            error.contains("JUSTOBOX_WEB_DIR"),
            "the error should name the override setting: {error}"
        );
        assert!(
            error.contains("justobox-web-assets-absent"),
            "the error should name the configured folder: {error}"
        );
    }

    #[test]
    fn a_manifest_entry_without_its_file_is_reported_by_name() {
        let web = WebDir::new(&[(
            "manifest.json",
            &manifest(&entry("/", "index.html", "text/html; charset=utf-8")),
        )]);
        let error = load(web.path()).unwrap_err().to_string();
        assert!(
            error.contains("index.html"),
            "the error should name the missing file: {error}"
        );
        assert!(
            error.contains("scripts/export-web.mjs"),
            "the error should rerun the export: {error}"
        );
    }

    #[test]
    fn manifest_file_paths_cannot_escape_the_web_folder() {
        for file in [
            "../index.html",
            "/etc/passwd",
            "a/../../index.html",
            "",
            "a//b",
            "C:drive",
            "a:b",
        ] {
            let web = WebDir::new(&[(
                "manifest.json",
                &manifest(&entry("/", file, "text/html; charset=utf-8")),
            )]);
            assert!(
                load(web.path()).is_err(),
                "file path {file:?} should be rejected"
            );
        }
    }

    #[cfg(unix)]
    #[test]
    fn a_symlinked_manifest_asset_cannot_escape_the_web_folder() {
        use std::os::unix::fs::symlink;
        let outside = WebDir::new(&[("outside.html", "<html>outside</html>")]);
        let web = WebDir::new(&[(
            "manifest.json",
            &manifest(&entry("/", "linked.html", "text/html; charset=utf-8")),
        )]);
        symlink(
            outside.path().join("outside.html"),
            web.path().join("linked.html"),
        )
        .unwrap();
        let error = load(web.path()).unwrap_err().to_string();
        assert!(
            error.contains("escapes the web folder"),
            "a symlink outside the folder must be named as an escape: {error}"
        );
    }

    #[test]
    fn duplicate_manifest_urls_are_rejected() {
        let web = WebDir::new(&[
            (
                "manifest.json",
                &manifest(&format!(
                    "{},{}",
                    entry("/", "index.html", "text/html; charset=utf-8"),
                    entry("/", "setup.html", "text/html; charset=utf-8"),
                )),
            ),
            ("index.html", "x"),
            ("setup.html", "y"),
        ]);
        assert!(
            load(web.path()).is_err(),
            "duplicate URLs must not both be served"
        );
    }
}
