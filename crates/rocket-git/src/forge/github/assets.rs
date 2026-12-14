use super::*;
use crate::{
    hosting::{NeutralDirectory, neutral_directory},
    local_files,
};
use std::{
    fs::{self, File},
    io::{self, Read, Write},
    path::Path,
};

const MAX_FILE: u64 = (2 << 30) - 1;

#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubFile {
    pub name: String,
    pub size: u64,
    pub sha256: String,
}
#[derive(Debug, PartialEq, Eq)]
pub struct GitHubAsset {
    pub id: u64,
    pub label: String,
    pub file: GitHubFile,
}
impl GitHubAsset {
    pub(super) fn parse(j: &Json) -> Result<Self> {
        let name = j
            .str("name")
            .filter(|s| !s.is_empty() && !s.chars().any(char::is_control))
            .ok_or_else(bad)?;
        let invalid_asset = || {
            invalid(
                "A release asset is incomplete or has no usable SHA-256. Check the draft on GitHub.",
            )
        };
        let digest = j
            .str("digest")
            .and_then(|s| s.strip_prefix("sha256:"))
            .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or_else(invalid_asset)?;
        if j.str("state") != Some("uploaded") {
            return Err(invalid_asset());
        }
        let label = match j.get("label") {
            Some(Json::String(s)) if s.len() <= 1024 => s.clone(),
            None | Some(Json::Null) => String::new(),
            _ => return Err(bad()),
        };
        Ok(Self {
            id: id(j, "id")?,
            label,
            file: GitHubFile {
                name: name.into(),
                size: j.u64("size").ok_or_else(bad)?,
                sha256: digest.to_ascii_lowercase(),
            },
        })
    }
}

// The SHA-256 reader checks cancellation between chunks. Copy exactly those
// bytes into the private transfer directory, including on very large uploads.
struct Source {
    input: File,
    output: Option<File>,
    count: u64,
    text: Option<Vec<u8>>,
}
impl Read for Source {
    fn read(&mut self, buf: &mut [u8]) -> io::Result<usize> {
        let n = self.input.read(buf)?;
        self.count += n as u64;
        if let Some(text) = &mut self.text {
            if buf[..n].contains(&0) {
                self.text = None;
            } else {
                text.extend_from_slice(&buf[..n]);
            }
        }
        if let Some(out) = &mut self.output {
            out.write_all(&buf[..n])?;
        }
        Ok(n)
    }
}
impl GitHubFile {
    pub(super) fn inspect(
        path: &Path,
        output: Option<File>,
        c: &CancellationToken,
    ) -> Result<Self> {
        let bad_file = || {
            invalid(
                "Choose one nonempty regular release file smaller than 2 GiB. Links and sensitive filenames are refused.",
            )
        };
        let name = path
            .file_name()
            .and_then(|n| n.to_str())
            .ok_or_else(bad_file)?;
        let lower = name.to_ascii_lowercase();
        if name.starts_with('.')
            || name.ends_with('.')
            || name.len() > 255
            || !name
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
            || ["id_rsa", "id_ed25519", "id_ecdsa", "id_dsa", "credentials"]
                .contains(&lower.as_str())
            || [".env", ".pem", ".key", ".p12", ".pfx", ".kdbx", ".jks"]
                .iter()
                .any(|s| lower.ends_with(s))
        {
            return Err(bad_file());
        }
        let meta = fs::symlink_metadata(path).map_err(|_| bad_file())?;
        if !meta.is_file()
            || local_files::redirected(&meta)
            || !(1..=MAX_FILE).contains(&meta.len())
        {
            return Err(bad_file());
        }
        let mut options = File::options();
        #[cfg(windows)]
        {
            use std::os::windows::fs::OpenOptionsExt;
            options.custom_flags(0x00200000); // FILE_FLAG_OPEN_REPARSE_POINT
        }
        let input = options.read(true).open(path).map_err(|_| bad_file())?;
        let opened = input.metadata().map_err(|_| bad_file())?;
        if !opened.is_file() || local_files::redirected(&opened) || opened.len() != meta.len() {
            return Err(bad_file());
        }
        #[cfg(any(target_os = "linux", target_os = "macos"))]
        if !local_files::opened_without_link(&input, path).map_err(|_| bad_file())? {
            return Err(bad_file());
        }
        let mut source = Source {
            input,
            output,
            count: 0,
            // Check small text assets (manifests, logs, checksums) without
            // loading release archives or executables into memory.
            text: (meta.len() <= 1024 * 1024).then(Vec::new),
        };
        let sha256 = crate::sha256_reader(&mut source, meta.len(), c).map_err(|e| match e {
            Error::Cancelled => e,
            _ => invalid("Could not read, snapshot or hash the release file. Check access, available space and file changes."),
        })?;
        if source.count != meta.len() {
            return Err(bad_file());
        }
        if let Some(bytes) = source.text
            && let Ok(text) = std::str::from_utf8(&bytes)
            && crate::scan_text_for_secret(text).is_some()
        {
            return Err(invalid(
                "A possible credential was found in the release file. Remove it before uploading.",
            ));
        }
        if let Some(out) = source.output {
            out.sync_all()
                .map_err(|e| Error::io("finish private upload snapshot", e))?;
        }
        Ok(Self {
            name: name.into(),
            size: source.count,
            sha256,
        })
    }
}

pub(super) struct Snapshot {
    pub directory: NeutralDirectory,
    pub file: GitHubFile,
}
impl Snapshot {
    pub fn new(path: &Path, c: &CancellationToken) -> Result<Self> {
        let directory = neutral_directory()?;
        let copy = directory.join("asset");
        let out = local_files::create_private_file(&copy)
            .map_err(|e| Error::io("prepare private upload snapshot", e))?;
        match GitHubFile::inspect(path, Some(out), c) {
            Ok(file) => Ok(Self { directory, file }),
            Err(e) => {
                let _ = fs::remove_file(copy);
                Err(e)
            }
        }
    }
}
impl Drop for Snapshot {
    fn drop(&mut self) {
        let _ = fs::remove_file(self.directory.join("asset"));
    }
}

impl GitHub<'_> {
    pub(super) fn upload(
        &self,
        draft: &GitHubDraft,
        file: &GitHubFile,
        snapshot: &Snapshot,
    ) -> Result<GitHubResult> {
        let suffix = format!("/releases/{}/assets?name={}", draft.id, encode(&file.name));
        if let Some(tx) = self.progress {
            let _ = tx.try_send(GitHubUploadProgress::Transferring(0));
        }
        let reply = self.write("release-upload", &suffix, None, Some(snapshot))?;
        if let Some(tx) = self.progress {
            let _ = tx.try_send(GitHubUploadProgress::Verifying);
        }
        let asset = GitHubAsset::parse(&reply).map_err(|_| unknown())?;
        // A draft might have been published by another client during a long transfer.
        if asset.file != *file
            || !asset.label.is_empty()
            || self
                .editable_release(draft.id)
                .map_err(|_| unknown())?
                .str("tag_name")
                != Some(draft.tag.as_str())
        {
            return Err(unknown());
        }
        Ok(GitHubResult::Uploaded { asset })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn snapshot_hashes_only_the_bytes_curl_will_send_and_cleans_up() {
        let dir = neutral_directory().unwrap();
        let file = dir.join("archive.zip");
        let original = b"\x00\xff\x7f\r\n";
        fs::write(&file, original).unwrap();
        let snapshot = Snapshot::new(&file, &CancellationToken::new()).unwrap();
        let transfer = snapshot.directory.join("asset");
        fs::write(&file, b"new bytes").unwrap();
        assert_eq!(snapshot.file.sha256, crate::sha256_bytes(original).unwrap());
        assert_eq!(fs::read(&transfer).unwrap(), original);
        drop(snapshot);
        assert!(!transfer.exists());
        assert!(!transfer.parent().unwrap().exists());
        fs::remove_file(file).unwrap();
    }

    #[test]
    fn release_files_require_a_regular_non_secret_input_and_honor_cancellation() {
        let dir = neutral_directory().unwrap();
        let c = CancellationToken::new();
        assert!(GitHubFile::inspect(&dir, None, &c).is_err());
        for name in [".env", "id_rsa", "cert.PFX", "secret.key", "file&name.zip"] {
            let file = dir.join(name);
            fs::write(&file, b"nonempty").unwrap();
            assert!(GitHubFile::inspect(&file, None, &c).is_err());
            fs::remove_file(file).unwrap();
        }
        let file = dir.join("manifest.json");
        fs::write(&file, format!("ghp_{}", "a".repeat(36))).unwrap();
        assert!(GitHubFile::inspect(&file, None, &c).is_err());
        fs::write(&file, b"safe").unwrap();
        c.cancel();
        assert!(matches!(Snapshot::new(&file, &c), Err(Error::Cancelled)));
        fs::remove_file(file).unwrap();
    }
}
