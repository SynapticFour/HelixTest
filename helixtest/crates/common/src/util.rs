// SPDX-License-Identifier: Apache-2.0
use anyhow::Result;
use sha2::{Digest, Sha256};
use std::fs::File;
use std::io::{BufReader, Read};
use std::path::{Path, PathBuf};
use std::time::SystemTime;

pub fn sha256_file<P: AsRef<Path>>(path: P) -> Result<String> {
    let file = File::open(path)?;
    let mut reader = BufReader::new(file);
    let mut hasher = Sha256::new();
    let mut buf = [0u8; 8192];
    loop {
        let n = reader.read(&mut buf)?;
        if n == 0 {
            break;
        }
        hasher.update(&buf[..n]);
    }
    let hash = hasher.finalize();
    Ok(format!("{:x}", hash))
}

pub fn sha256_bytes(data: &[u8]) -> String {
    let mut hasher = Sha256::new();
    hasher.update(data);
    format!("{:x}", hasher.finalize())
}

/// SHA-256 of `path` only if it exists and `mtime >= not_before` (this run).
/// Refuses stale fixtures that would otherwise false-green checksum tests.
pub fn sha256_file_if_fresh(path: impl AsRef<Path>, not_before: SystemTime) -> Result<String> {
    let path = path.as_ref();
    if !path.exists() {
        anyhow::bail!("missing file {}", path.display());
    }
    let mtime = std::fs::metadata(path)?.modified()?;
    if mtime < not_before {
        anyhow::bail!(
            "local file {} is older than this run (mtime before submit); refusing stale fixture",
            path.display()
        );
    }
    sha256_file(path)
}

/// RFC 3986 unreserved path-segment encoding.
pub fn percent_encode_path_segment(s: &str) -> String {
    let mut out = String::with_capacity(s.len());
    for b in s.bytes() {
        match b {
            b'A'..=b'Z' | b'a'..=b'z' | b'0'..=b'9' | b'-' | b'_' | b'.' | b'~' => {
                out.push(b as char)
            }
            _ => out.push_str(&format!("%{:02X}", b)),
        }
    }
    out
}

fn directory_has_profiles(dir: &Path) -> bool {
    dir.join("profiles").is_dir()
}

/// Walk `start` and its parents for a directory that contains `profiles/`.
fn root_beside(start: &Path) -> Option<PathBuf> {
    let mut current = Some(start.to_path_buf());
    for _ in 0..8 {
        let Some(dir) = current else {
            break;
        };
        if directory_has_profiles(&dir) {
            return Some(dir);
        }
        current = dir.parent().map(|parent| parent.to_path_buf());
    }
    None
}

fn compiled_helixtest_root() -> Option<PathBuf> {
    let manifest = Path::new(env!("CARGO_MANIFEST_DIR"));
    manifest
        .parent()
        .and_then(|parent| parent.parent())
        .map(|dir| dir.to_path_buf())
        .filter(|dir| directory_has_profiles(dir))
}

/// `explicit` is `HELIXTEST_ROOT`. `executable` is the CLI path.
/// A release archive extracts `helixtest` and `profiles/` in one directory.
/// The path compiled into a `cargo build` is the fallback for this checkout.
pub fn resolve_helixtest_root(
    explicit: Option<&Path>,
    executable: Option<&Path>,
) -> Result<PathBuf> {
    if let Some(dir) = explicit {
        if directory_has_profiles(dir) {
            return Ok(dir.to_path_buf());
        }
        return Err(anyhow::anyhow!(
            "HELIXTEST_ROOT={} has no profiles directory",
            dir.display()
        ));
    }
    if let Some(exe) = executable {
        if let Some(parent) = exe.parent() {
            if let Some(found) = root_beside(parent) {
                return Ok(found);
            }
        }
    }
    compiled_helixtest_root().ok_or_else(|| {
        anyhow::anyhow!(
            "cannot find profiles next to the executable or under the compiled helixtest tree"
        )
    })
}

/// Directory containing `profiles/` and `test-data/` (the `helixtest/` tree).
pub fn helixtest_root() -> Result<PathBuf> {
    let explicit = std::env::var("HELIXTEST_ROOT").ok().and_then(|raw| {
        let trimmed = raw.trim();
        if trimmed.is_empty() {
            None
        } else {
            Some(PathBuf::from(trimmed))
        }
    });
    let executable = std::env::current_exe().ok();
    resolve_helixtest_root(explicit.as_deref(), executable.as_deref())
}

pub fn profiles_dir() -> Result<PathBuf> {
    Ok(helixtest_root()?.join("profiles"))
}

pub fn test_data_dir() -> Result<PathBuf> {
    Ok(helixtest_root()?.join("test-data"))
}

/// Level 0: the spec path answered. 2xx or 401 (auth required). 404/405 fail.
pub fn level0_reachable_ok(status: reqwest::StatusCode) -> bool {
    status.is_success() || status.as_u16() == 401
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::fs;

    #[test]
    fn explicit_root_must_contain_profiles() {
        let root = std::env::temp_dir().join(format!("ht-root-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("profiles")).unwrap();
        let found = resolve_helixtest_root(Some(&root), None).unwrap();
        assert_eq!(found, root);
        fs::remove_dir_all(&root).unwrap();
        let err = resolve_helixtest_root(Some(&root), None).unwrap_err();
        assert!(err.to_string().contains("profiles"));
    }

    #[test]
    fn profiles_beside_the_executable_are_used() {
        let root = std::env::temp_dir().join(format!("ht-exe-{}", std::process::id()));
        let _ = fs::remove_dir_all(&root);
        fs::create_dir_all(root.join("profiles")).unwrap();
        let exe = root.join("helixtest");
        let found = resolve_helixtest_root(None, Some(&exe)).unwrap();
        assert_eq!(found, root);
        fs::remove_dir_all(&root).unwrap();
    }
}
