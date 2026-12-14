//! Browsing summaries are never used as write authority. A preview reads the
//! selected object again, including every asset and its digest for a draft.
use super::*;

#[derive(Debug)]
pub struct GitHubWorkflow {
    pub id: u64,
    pub name: String,
    pub path: String,
}

/// One release as the Releases list shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubRelease {
    pub id: u64,
    pub tag: String,
    pub target: String,
    pub title: String,
    pub notes: String,
    pub draft: bool,
    pub prerelease: bool,
    /// When GitHub created it, and when it was published (none for a draft), in Unix seconds.
    pub created: Option<u64>,
    pub published: Option<u64>,
    /// The login of the account that created it.
    pub author: Option<String>,
    /// Its page on GitHub, only when GitHub names one under this repository's releases.
    pub link: Option<String>,
    pub assets: Vec<GitHubListedAsset>,
}

/// One file of a listed release.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubListedAsset {
    pub name: String,
    pub size: u64,
    pub downloads: u64,
    /// GitHub's SHA-256 of the file in lowercase hex. Older files have none.
    pub sha256: Option<String>,
}

/// Release notes GitHub wrote from the changes since the previous release. GitHub saves
/// nothing: they are only text for the New draft form.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct GitHubGeneratedNotes {
    pub title: String,
    pub notes: String,
}

impl ForgeRepository {
    /// The repository's Releases page on its server.
    pub fn releases_url(&self) -> String {
        format!("{}/{}/releases", self.config().server(), self.encoded())
    }
    /// A published release's page, for a release whose own link isn't known yet.
    pub fn release_url(&self, tag: &str) -> String {
        let tag = tag.split('/').map(encode).collect::<Vec<_>>().join("/");
        format!("{}/tag/{tag}", self.releases_url())
    }
}

impl ForgeSession {
    /// List active workflows. GitHub only determines dispatch eligibility on submission.
    pub fn github_workflows(&self, repo: &ForgeRepository, c: &CancellationToken) -> Result<Vec<GitHubWorkflow>> {
        let api = self.github(repo, c)?;
        let mut workflows = Vec::new();
        for page in 1..=20 {
            let (json, headers) = api.read(&format!("/actions/workflows?per_page=100&page={page}"))?;
            let rows = json.get("workflows").and_then(Json::array).ok_or_else(bad)?;
            for row in rows {
                if row.str("state") != Some("active") {
                    continue;
                }
                let path = row.str("path").ok_or_else(bad)?;
                if !path.starts_with(".github/workflows/") {
                    continue;
                }
                let name = row.str("name").unwrap_or(path);
                api.safe_text(name)?;
                api.safe_text(path)?;
                workflows.push(GitHubWorkflow {
                    id: id(row, "id")?,
                    name: name.into(),
                    path: path.into(),
                });
            }
            if !more(&headers, rows.len(), 100)? {
                return Ok(workflows);
            }
        }
        fail(ForgeFailure::InvalidPagination)
    }

    /// Return one page and whether a subsequent page can be requested.
    pub fn github_releases(
        &self,
        repo: &ForgeRepository,
        page: usize,
        c: &CancellationToken,
    ) -> Result<(Vec<GitHubRelease>, bool)> {
        let api = self.github(repo, c)?;
        if page == 0 {
            return fail(ForgeFailure::InvalidPagination);
        }
        let (json, headers) = api.read(&format!("/releases?per_page=30&page={page}"))?;
        let rows = json.array().ok_or_else(bad)?;
        let base = repo.releases_url();
        let mut releases = Vec::new();
        for row in rows {
            releases.push(release(&api, row, &base)?);
        }
        Ok((releases, more(&headers, rows.len(), 30)?))
    }

    /// GitHub's latest release: its newest published full release, unless another was
    /// made the latest. None when the repository has no published full release.
    pub fn github_latest_release(&self, repo: &ForgeRepository, c: &CancellationToken) -> Result<Option<u64>> {
        let api = self.github(repo, c)?;
        match api.get("/releases/latest") {
            Ok(json) => id(&json, "id").map(Some),
            Err(Error::Forge(ForgeFailure::NotFound)) => Ok(None),
            Err(e) => Err(e),
        }
    }

    /// Ask GitHub to write release notes for `tag` at `target` from the merged pull
    /// requests since the previous release. A POST that changes nothing on GitHub.
    pub fn github_release_notes(
        &self,
        repo: &ForgeRepository,
        tag: &str,
        target: &str,
        c: &CancellationToken,
    ) -> Result<GitHubGeneratedNotes> {
        let api = self.github(repo, c)?;
        validate_branch(tag)?;
        if !is_sha(target) {
            validate_branch(target)?;
        }
        api.safe_text(tag)?;
        api.safe_text(target)?;
        let body = format!(r#"{{"tag_name":{},"target_commitish":{}}}"#, quote(tag), quote(target));
        let (json, _) = self.request_content(
            "github-preview",
            "generate_release_notes",
            "POST",
            &format!("{}/releases/generate-notes", api.base),
            Some(&body),
            false,
            transport::Content::GitHub {
                status: 200,
                upload: None,
                progress: None,
            },
            c,
        )?;
        let title = json.str("name").ok_or_else(bad)?;
        let notes = json.str("body").ok_or_else(bad)?;
        // GitHub bounds a release body in characters.
        if title.len() > 256 || title.chars().any(char::is_control) || notes.chars().count() > 125_000 {
            return Err(bad());
        }
        api.safe_text(title)?;
        api.safe_text(notes)?;
        Ok(GitHubGeneratedNotes {
            title: title.into(),
            notes: notes.into(),
        })
    }
}

/// One row of the release list. `base` is the repository's Releases page.
fn release(api: &GitHub, row: &Json, base: &str) -> Result<GitHubRelease> {
    let tag = row.str("tag_name").ok_or_else(bad)?;
    let target = row.str("target_commitish").ok_or_else(bad)?;
    let title = releases::optional_text(row, "name")?;
    let notes = releases::optional_text(row, "body")?;
    for text in [tag, target, title, notes] {
        api.safe_text(text)?;
    }
    let author = match row.get("author").and_then(|a| a.str("login")) {
        Some(login) if !login.is_empty() && login.len() <= 100 && !login.chars().any(char::is_control) => {
            api.safe_text(login)?;
            Some(login.to_owned())
        }
        _ => None,
    };
    // Older published assets may have no digest. Only the reviewed
    // mutation path requires complete, SHA-256 verified assets.
    let mut assets = Vec::new();
    for asset in row.get("assets").and_then(Json::array).ok_or_else(bad)? {
        let name = asset.str("name").ok_or_else(bad)?;
        api.safe_text(name)?;
        assets.push(GitHubListedAsset {
            name: name.to_owned(),
            size: asset.u64("size").ok_or_else(bad)?,
            downloads: asset.u64("download_count").unwrap_or(0),
            sha256: asset
                .str("digest")
                .and_then(|d| d.strip_prefix("sha256:"))
                .filter(|s| s.len() == 64 && s.bytes().all(|b| b.is_ascii_hexdigit()))
                .map(str::to_ascii_lowercase),
        });
    }
    let time = |key| row.str(key).and_then(checks::timestamp);
    Ok(GitHubRelease {
        id: id(row, "id")?,
        tag: tag.into(),
        target: target.into(),
        title: title.into(),
        notes: notes.into(),
        draft: row.bool("draft").ok_or_else(bad)?,
        prerelease: row.bool("prerelease").ok_or_else(bad)?,
        created: time("created_at"),
        published: time("published_at"),
        author,
        link: row.str("html_url").filter(|url| release_link(url, base)).map(str::to_owned),
        assets,
    })
}

/// Whether `url` is a plain link to a page under `base`, the repository's Releases page.
/// Any other link from a response is dropped; the page builds its own from the tag. A
/// "." or ".." segment, written out or percent-encoded, could climb out of the page.
fn release_link(url: &str, base: &str) -> bool {
    let prefix = format!("{base}/");
    let dots = |segment: &str| {
        let s = segment.to_ascii_lowercase().replace("%2e", ".");
        s == "." || s == ".."
    };
    url.len() <= 2048
        && url.len() > prefix.len()
        && url.is_ascii()
        && !url.bytes().any(|b| b <= b' ' || matches!(b, b'"' | b'\\' | b'<' | b'>' | b'`' | b'#'))
        && url.get(..prefix.len()).is_some_and(|p| p.eq_ignore_ascii_case(&prefix))
        && !url[prefix.len()..].split(['/', '?']).any(dots)
}

// Never follow a URL from a response. Rebuild the next request against our repository.
fn more(headers: &[(String, String)], count: usize, limit: usize) -> Result<bool> {
    let next = pagination::next_link(headers)?.map_or(count == limit, |url| url.is_some());
    if count > limit || (next && count == 0) {
        return fail(ForgeFailure::InvalidPagination);
    }
    Ok(next)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn listing_pages_stop_and_reject_impossible_counts() {
        assert!(more(&[], 30, 30).unwrap());
        assert!(!more(&[], 29, 30).unwrap());
        assert!(more(&[], 31, 30).is_err());
        let headers = [("link".into(), "<https://invalid.example/>; rel=\"next\"".into())];
        assert!(more(&headers, 1, 30).unwrap());
        assert!(more(&headers, 0, 30).is_err());
    }

    #[test]
    fn only_links_under_the_repository_releases_page_are_kept() {
        let base = "https://github.com/team/sample/releases";
        assert!(release_link("https://github.com/team/sample/releases/tag/v1.4.0", base));
        // GitHub names the repository as it is spelled there, not as the remote spells it.
        assert!(release_link("https://github.com/Team/Sample/releases/tag/untagged-3f1c", base));
        for url in [
            "https://github.com/team/sample/releases/",
            "https://github.com/team/sample/releasesX/tag/v1",
            "https://github.com/team/other/releases/tag/v1",
            "https://evil.example/team/sample/releases/tag/v1",
            "http://github.com/team/sample/releases/tag/v1",
            "https://github.com/team/sample/releases/tag/v1 x",
            "https://github.com/team/sample/releases/tag/v1#x",
            "https://github.com/team/sample/releases/tag/\u{e9}",
            "https://github.com/team/sample/releases/../../other/repo",
            "https://github.com/team/sample/releases/tag/%2E%2e/x",
            "https://github.com/team/sample/releases/./tag",
        ] {
            assert!(!release_link(url, base), "{url}");
        }
    }
}
