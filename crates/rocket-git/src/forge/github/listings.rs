//! Browsing summaries are never used as write authority. A preview reads the
//! selected object again, including every asset and its digest for a draft.
use super::*;

#[derive(Debug)]
pub struct GitHubWorkflow {
    pub id: u64,
    pub name: String,
    pub path: String,
}

#[derive(Debug)]
pub struct GitHubRelease {
    pub id: u64,
    pub tag: String,
    pub target: String,
    pub title: String,
    pub notes: String,
    pub draft: bool,
    pub prerelease: bool,
    pub assets: Vec<(String, u64)>,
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
        let mut releases = Vec::new();
        for row in rows {
            let tag = row.str("tag_name").ok_or_else(bad)?;
            let target = row.str("target_commitish").ok_or_else(bad)?;
            let title = releases::optional_text(row, "name")?;
            let notes = releases::optional_text(row, "body")?;
            for text in [tag, target, title, notes] {
                api.safe_text(text)?;
            }
            // Older published assets may have no digest. Only the reviewed
            // mutation path requires complete, SHA-256 verified assets.
            let mut assets = Vec::new();
            for asset in row.get("assets").and_then(Json::array).ok_or_else(bad)? {
                let name = asset.str("name").ok_or_else(bad)?;
                api.safe_text(name)?;
                assets.push((name.to_owned(), asset.u64("size").ok_or_else(bad)?));
            }
            releases.push(GitHubRelease {
                id: id(row, "id")?,
                tag: tag.into(),
                target: target.into(),
                title: title.into(),
                notes: notes.into(),
                draft: row.bool("draft").ok_or_else(bad)?,
                prerelease: row.bool("prerelease").ok_or_else(bad)?,
                assets,
            });
        }
        Ok((releases, more(&headers, rows.len(), 30)?))
    }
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
}
