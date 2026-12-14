use super::*;
use std::collections::BTreeSet;

#[derive(Debug, PartialEq, Eq)]
pub struct GitHubDraft {
    pub id: u64,
    pub tag: String,
    pub target: String,
    pub title: String,
    pub notes: String,
    pub prerelease: bool,
    pub assets: Vec<GitHubAsset>,
}

pub(super) fn optional_text<'a>(j: &'a Json, key: &str) -> Result<&'a str> {
    match j.get(key) {
        Some(Json::Null) => Ok(""),
        Some(Json::String(s)) => Ok(s),
        _ => Err(bad()),
    }
}

impl GitHub<'_> {
    // Only the presence of a next page is trusted. Rebuild every request
    // locally so pagination links cannot change the repository or host.
    fn each(&self, suffix: &str, mut visit: impl FnMut(&Json) -> Result<()>) -> Result<()> {
        for page in 1..=20 {
            let (j, headers) = self.read(&format!("{suffix}?per_page=100&page={page}"))?;
            let rows = j.array().ok_or_else(bad)?;
            for row in rows {
                visit(row)?;
            }
            match pagination::next_link(&headers)? {
                Some(None) => return Ok(()),
                None if rows.len() < 100 => return Ok(()),
                _ if rows.is_empty() => return fail(ForgeFailure::InvalidPagination),
                _ => (),
            }
        }
        Err(invalid(
            "The release list is too large to review completely.",
        ))
    }

    fn target(&self, target: &str) -> Result<String> {
        if is_sha(target) {
            let j = self.get(&format!("/commits/{target}"))?;
            let oid = sha(&j)?;
            if !target.eq_ignore_ascii_case(oid) {
                return Err(bad());
            }
            return Ok(oid.to_owned());
        }
        self.reference("heads", target)?.ok_or_else(|| {
            invalid("Choose a GitHub branch or full commit SHA for the release target.")
        })
    }

    pub(super) fn new_draft(
        &self,
        tag: &str,
        target: &str,
        title: &str,
        notes: &str,
    ) -> Result<(String, bool, GitHubChange)> {
        validate_branch(tag)?;
        if title.trim().is_empty()
            || title.len() > 256
            || title.chars().any(char::is_control)
            || notes.len() > 125000
        {
            return Err(invalid(
                "Choose a single-line release title up to 256 bytes and notes up to 125000 bytes.",
            ));
        }
        self.safe_text(tag)?;
        self.safe_text(title)?;
        self.safe_text(notes)?;
        // The release-by-tag endpoint omits drafts. List authenticated releases instead.
        self.each("/releases", |row| {
            if optional_text(row, "tag_name")? == tag {
                return Err(invalid(
                    "A GitHub release or draft already exists for this tag.",
                ));
            }
            Ok(())
        })?;
        let commit = self.target(target)?;
        let existing = self.reference("tags", tag)?;
        if existing.as_ref().is_some_and(|oid| *oid != commit) {
            return Err(invalid(
                "The GitHub tag points to a different commit. Rocket never moves a release tag.",
            ));
        }
        Ok((commit, existing.is_some(), GitHubChange::Create))
    }

    fn assets(&self, release: u64) -> Result<Vec<GitHubAsset>> {
        let mut assets = Vec::new();
        let mut names = BTreeSet::new();
        self.each(&format!("/releases/{release}/assets"), |row| {
            let asset = GitHubAsset::parse(row)?;
            self.safe_text(&asset.file.name)?;
            self.safe_text(&asset.label)?;
            if !names.insert(asset.file.name.to_lowercase()) {
                return Err(bad());
            }
            assets.push(asset);
            Ok(())
        })?;
        assets.sort_by_key(|a| a.id);
        if assets.windows(2).any(|pair| pair[0].id == pair[1].id) {
            return Err(bad());
        }
        Ok(assets)
    }

    pub(super) fn editable_release(&self, release: u64) -> Result<Json> {
        let j = self.get(&format!("/releases/{release}"))?;
        if release == 0
            || j.u64("id") != Some(release)
            || j.bool("draft") != Some(true)
            || j.bool("immutable") == Some(true)
        {
            return Err(invalid(
                "Choose an editable GitHub draft by its numeric release ID.",
            ));
        }
        let expected = format!(
            "https://uploads.github.com{}/releases/{release}/assets{{?name,label}}",
            self.base
        );
        if !j
            .str("upload_url")
            .is_some_and(|s| s.eq_ignore_ascii_case(&expected))
        {
            return Err(bad());
        }
        Ok(j)
    }

    pub(super) fn draft(&self, release: u64) -> Result<(GitHubDraft, String, bool)> {
        let j = self.editable_release(release)?;
        let tag = j.str("tag_name").ok_or_else(bad)?;
        let title = optional_text(&j, "name")?;
        let notes = optional_text(&j, "body")?;
        let target = j.str("target_commitish").ok_or_else(bad)?;
        let prerelease = j.bool("prerelease").ok_or_else(bad)?;
        self.safe_text(title)?;
        self.safe_text(notes)?;
        self.safe_text(target)?;
        let assets = self.assets(release)?;
        // GitHub ignores target_commitish for existing tags. Pin the effective
        // commit, and refuse a tag that contradicts an explicit commit target.
        let existing = self.reference("tags", tag)?;
        let commit = match &existing {
            Some(oid) if is_sha(target) && !target.eq_ignore_ascii_case(oid) => {
                return Err(invalid(
                    "The existing tag conflicts with the draft's commit target.",
                ));
            }
            Some(oid) => oid.clone(),
            None => self.target(target)?,
        };
        Ok((
            GitHubDraft {
                id: release,
                tag: tag.into(),
                target: target.into(),
                title: title.into(),
                notes: notes.into(),
                prerelease,
                assets,
            },
            commit,
            existing.is_some(),
        ))
    }

    pub(super) fn create(
        &self,
        tag: &str,
        title: &str,
        notes: &str,
        prerelease: bool,
        commit: &str,
    ) -> Result<GitHubResult> {
        let body = format!(
            r#"{{"tag_name":{},"target_commitish":{},"name":{},"body":{},"draft":true,"prerelease":{},"make_latest":"false"}}"#,
            quote(tag),
            quote(commit),
            quote(title),
            quote(notes),
            prerelease
        );
        let j = self.write("release-create", "/releases", Some(&body), None)?;
        let release_id = id(&j, "id").map_err(|_| unknown())?;
        if j.bool("draft") != Some(true)
            || j.str("tag_name") != Some(tag)
            || j.str("target_commitish") != Some(commit)
            || j.str("name") != Some(title)
            || optional_text(&j, "body").ok() != Some(notes)
            || j.bool("prerelease") != Some(prerelease)
        {
            return Err(unknown());
        }
        Ok(GitHubResult::Created { release_id })
    }

    pub(super) fn publish(
        &self,
        draft: &GitHubDraft,
        latest: bool,
        commit: &str,
    ) -> Result<GitHubResult> {
        let body = format!(
            r#"{{"draft":false,"target_commitish":{},"make_latest":"{}"}}"#,
            quote(commit),
            latest
        );
        let j = self.write(
            "release-publish",
            &format!("/releases/{}", draft.id),
            Some(&body),
            None,
        )?;
        if j.u64("id") != Some(draft.id)
            || j.bool("draft") != Some(false)
            || j.str("tag_name") != Some(draft.tag.as_str())
            || j.bool("prerelease") != Some(draft.prerelease)
            || optional_text(&j, "name").ok() != Some(draft.title.as_str())
            || optional_text(&j, "body").ok() != Some(draft.notes.as_str())
            || self
                .reference("tags", &draft.tag)
                .map_err(|_| unknown())?
                .as_deref()
                != Some(commit)
            || self.assets(draft.id).map_err(|_| unknown())? != draft.assets
            || (latest
                && self
                    .get("/releases/latest")
                    .map_err(|_| unknown())?
                    .u64("id")
                    != Some(draft.id))
        {
            return Err(unknown());
        }
        Ok(GitHubResult::Published {
            release_id: draft.id,
        })
    }
}
