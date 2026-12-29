//! What a request may reach: nothing outside the root, and no secrets unless allowed.
//!
//! The checks guard against the requests of an agent. They do not guard against
//! another local program that swaps a folder for a link while a request runs, and
//! a hard link inside the root to a file outside it looks like any other file.

use crate::{Code, Error, Result};
use std::{
    fs::{self, File},
    io::Read,
    path::{Component, Path, PathBuf},
};

/// A path that has been checked.
#[derive(Debug)]
pub(crate) struct Place {
    /// With every link followed; inside the root.
    pub full: PathBuf,
    /// The same, relative to the root; empty for the root itself.
    pub relative: PathBuf,
    pub exists: bool,
}

/// Follows `path` from `root` one part at a time, so that nothing outside is ever
/// looked at. `root` must be canonical; `spelled` is how it was given, which may
/// differ (a link on the way, or `C:\` against `\\?\C:\`) and is accepted too.
pub(crate) fn resolve(root: &Path, spelled: &Path, path: &Path) -> Result<Place> {
    let outside = || Error::new(Code::OutsideRoot).with("path", crate::Name(path.to_path_buf()));
    let rest = if path.has_root() || matches!(path.components().next(), Some(Component::Prefix(_))) {
        path.strip_prefix(root).or_else(|_| path.strip_prefix(spelled)).map_err(|_| outside())?
    } else {
        path
    };
    let (mut full, mut exists) = (root.to_path_buf(), true);
    for part in rest.components() {
        match part {
            Component::CurDir => {}
            Component::ParentDir => {
                if full == root {
                    return Err(outside());
                }
                full.pop();
                exists = full.exists();
            }
            Component::Normal(name) => {
                // On Windows a colon reaches a hidden stream of a file, under another name.
                if cfg!(windows) && name.as_encoded_bytes().contains(&b':') {
                    return Err(outside());
                }
                full.push(name);
                if fs::symlink_metadata(&full).is_ok() {
                    // A link that leads nowhere could lead anywhere later.
                    full = fs::canonicalize(&full).map_err(|_| outside())?;
                    if !full.starts_with(root) {
                        return Err(outside());
                    }
                    exists = true;
                } else {
                    exists = false;
                }
            }
            _ => return Err(outside()),
        }
    }
    let relative = full.strip_prefix(root).map_err(|_| outside())?.to_path_buf();
    Ok(Place { full, relative, exists })
}

fn lower(name: &std::ffi::OsStr) -> String {
    name.to_string_lossy().to_lowercase()
}

/// Whether the name alone says that a file holds passwords or keys.
pub(crate) fn secret_name(path: &Path) -> bool {
    let parts: Vec<String> = path.iter().map(lower).collect();
    let Some((name, folders)) = parts.split_last() else { return false };
    if parts.iter().any(|p| matches!(p.as_str(), ".ssh" | ".aws" | ".gnupg")) {
        return true;
    }
    // Remote addresses in it can carry tokens.
    if name == "config" && folders.iter().any(|f| f == ".git") {
        return true;
    }
    // A backup of a secret holds the same secret.
    let mut name = name.as_str();
    while let Some(kept) = ["~", ".bak", ".old", ".orig", ".backup"].iter().find_map(|e| name.strip_suffix(e))
    {
        name = kept;
    }
    let example = [".example", ".sample", ".template", ".dist"].iter().any(|e| name.ends_with(e));
    if !example && (name == ".env" || name.starts_with(".env.") || name.ends_with(".env") || name == ".envrc")
    {
        return true;
    }
    let endings = [".pem", ".key", ".p12", ".pfx", ".jks", ".keystore", ".ppk", ".kdbx", ".tfstate"];
    let names = [
        "id_rsa",
        "id_dsa",
        "id_ecdsa",
        "id_ed25519",
        "credentials",
        "credentials.json",
        "credentials.toml",
        ".netrc",
        "_netrc",
        ".npmrc",
        ".pypirc",
        ".git-credentials",
        ".htpasswd",
        "secrets.json",
        "secrets.toml",
        "secrets.yaml",
        "secrets.yml",
    ];
    endings.iter().any(|e| name.ends_with(e))
        || names.contains(&name)
        || (name.starts_with("service-account") && name.ends_with(".json"))
}

/// Whether a file starts like a private key, whatever it is called.
pub(crate) fn secret_start(start: &[u8]) -> bool {
    let line = start.trim_ascii_start();
    let line = &line[..memchr::memchr(b'\n', line).unwrap_or(line.len()).min(100)];
    line.starts_with(b"-----BEGIN") && memchr::memmem::find(line, b"PRIVATE KEY").is_some()
}

/// The test used by searches. Reading the start of every file costs a little time, but
/// a key saved under an ordinary name must not show up in results.
pub(crate) fn secret_file(full: &Path, relative: &Path) -> bool {
    if secret_name(relative) {
        return true;
    }
    if !fs::metadata(full).is_ok_and(|m| m.is_file()) {
        return false;
    }
    let mut start = Vec::new();
    File::open(full).and_then(|f| f.take(256).read_to_end(&mut start)).is_ok() && secret_start(&start)
}

/// Inside a repository's own folder, where a written hook would later be run.
pub(crate) fn in_git(path: &Path) -> bool {
    path.iter().any(|p| lower(p) == ".git")
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn knows_secret_names() {
        for yes in [
            ".env",
            "a/.ENV",
            ".env.local",
            "prod.env",
            "k/server.pem",
            "X.KEY",
            "id_rsa",
            ".ssh/known_hosts",
            "a/.aws/config",
            ".git/config",
            "credentials.json",
            "service-account-1.json",
            "id_rsa.bak",
            "a/.env~",
            "server.key.old",
            ".npmrc",
        ] {
            assert!(secret_name(Path::new(yes)), "{yes}");
        }
        for no in [".env.example", "env.rs", "id_rsa.pub", "config", "src/keys.rs", "monkey", ".git/HEAD"] {
            assert!(!secret_name(Path::new(no)), "{no}");
        }
        assert!(secret_start(b"-----BEGIN OPENSSH PRIVATE KEY-----\nabc"));
        assert!(!secret_start(b"let a = \"-----BEGIN PRIVATE KEY-----\";"));
        assert!(!secret_start(b"-----BEGIN CERTIFICATE-----\nPRIVATE KEY"));
    }
}
