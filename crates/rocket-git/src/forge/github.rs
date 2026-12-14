//! Reviewed GitHub.com workflow dispatch and draft release operations.
//! Each confirmation consumes one session-bound preview and sends at most one write.
use super::*;
use std::collections::BTreeMap;
use std::sync::mpsc::SyncSender;

mod assets;
mod listings;
mod releases;
use assets::Snapshot;
pub use assets::{GitHubAsset, GitHubFile};
pub use listings::{GitHubGeneratedNotes, GitHubListedAsset, GitHubRelease, GitHubWorkflow};
pub use releases::GitHubDraft;

/// How long a preview may be confirmed.
const REVIEW_FOR: Duration = Duration::from_secs(120);

#[derive(Clone, Debug)]
pub enum GitHubRequest {
    Run {
        workflow: String,
        reference: String,
        inputs: BTreeMap<String, String>,
    },
    Create {
        tag: String,
        target: String,
        title: String,
        notes: String,
        prerelease: bool,
    },
    Upload {
        release_id: u64,
        file: PathBuf,
    },
    Publish {
        release_id: u64,
        latest: bool,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub enum GitHubChange {
    Run {
        workflow_id: u64,
        path: String,
    },
    Create,
    Upload {
        draft: GitHubDraft,
        file: GitHubFile,
    },
    Publish {
        draft: GitHubDraft,
    },
}

#[derive(Debug, PartialEq, Eq)]
pub struct GitHubPlan {
    pub repository_id: u64,
    pub private: bool,
    pub commit: String,
    pub tag_exists: bool,
    pub change: GitHubChange,
}

pub struct GitHubPreview {
    session: u64,
    repository: ForgeRepository,
    request: GitHubRequest,
    plan: GitHubPlan,
    digest: String,
    created: Instant,
}
impl GitHubPreview {
    pub fn request(&self) -> &GitHubRequest {
        &self.request
    }
    pub fn plan(&self) -> &GitHubPlan {
        &self.plan
    }
    pub fn review_digest(&self) -> &str {
        &self.digest
    }
    /// How much longer it may be confirmed; zero once it expired.
    pub fn remaining(&self) -> Duration {
        REVIEW_FOR.saturating_sub(self.created.elapsed())
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum GitHubUploadProgress {
    Transferring(u8),
    Verifying,
}

pub enum GitHubResult {
    Run { run_id: u64 },
    Created { release_id: u64 },
    Uploaded { asset: GitHubAsset },
    Published { release_id: u64 },
}

fn bad() -> Error {
    Error::Forge(ForgeFailure::InvalidResponse)
}
fn unknown() -> Error {
    Error::Forge(ForgeFailure::OutcomeUnknown)
}
fn id(j: &Json, key: &str) -> Result<u64> {
    j.u64(key).filter(|v| *v != 0).ok_or_else(bad)
}
fn is_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit()) && s.bytes().any(|b| b != b'0')
}
fn sha(j: &Json) -> Result<&str> {
    j.str("sha").filter(|s| is_sha(s)).ok_or_else(bad)
}

struct GitHub<'a> {
    session: &'a ForgeSession,
    base: String,
    cancel: &'a CancellationToken,
    progress: Option<&'a SyncSender<GitHubUploadProgress>>,
}

impl ForgeSession {
    fn github<'a>(&'a self, repo: &ForgeRepository, c: &'a CancellationToken) -> Result<GitHub<'a>> {
        self.check_repository(repo)?;
        if self.config.provider() != ForgeProvider::GitHub || self.authorization.is_empty() {
            return fail(ForgeFailure::Unsupported);
        }
        let api = GitHub::new(self, repo, c);
        api.safe_text(repo.path())?;
        Ok(api)
    }

    pub fn preview_github(
        &self,
        repo: &ForgeRepository,
        request: &GitHubRequest,
        c: &CancellationToken,
    ) -> Result<GitHubPreview> {
        let api = self.github(repo, c)?;
        let plan = api.plan(repo, request, None)?;
        let digest = self.review_digest(
            "github-v1",
            &[repo.path(), &format!("{request:?}"), &format!("{plan:?}")],
        )?;
        Ok(GitHubPreview {
            session: self.id,
            repository: repo.clone(),
            request: request.clone(),
            plan,
            digest,
            created: Instant::now(),
        })
    }

    pub fn submit_github(&self, p: GitHubPreview, c: &CancellationToken) -> Result<GitHubResult> {
        self.submit_github_with_progress(p, c, None)
    }

    pub fn submit_github_with_progress(
        &self,
        p: GitHubPreview,
        c: &CancellationToken,
        progress: Option<&SyncSender<GitHubUploadProgress>>,
    ) -> Result<GitHubResult> {
        if p.session != self.id || p.created.elapsed() > REVIEW_FOR {
            return Err(invalid(
                "workflow_review_stale: This GitHub preview expired or belongs to a different session. Preview again.",
            ));
        }
        let mut api = GitHub::new(self, &p.repository, c);
        api.progress = progress;
        // Freeze the bytes before the final remote checks, never reopen the input for curl.
        let snapshot = match &p.request {
            GitHubRequest::Upload { file, .. } => Some(Snapshot::new(file, c)?),
            _ => None,
        };
        if api.plan(&p.repository, &p.request, snapshot.as_ref())? != p.plan {
            return Err(invalid(
                "workflow_review_stale: GitHub or the selected file changed. Preview again.",
            ));
        }
        c.check()?;
        match (&p.request, &p.plan.change) {
            (
                GitHubRequest::Run {
                    reference, inputs, ..
                },
                GitHubChange::Run { workflow_id, .. },
            ) => api.run(*workflow_id, reference, inputs, &p.plan.commit),
            (
                GitHubRequest::Create {
                    tag,
                    title,
                    notes,
                    prerelease,
                    ..
                },
                GitHubChange::Create,
            ) => api.create(tag, title, notes, *prerelease, &p.plan.commit),
            (_, GitHubChange::Upload { draft, file }) => {
                api.upload(draft, file, snapshot.as_ref().ok_or_else(bad)?)
            }
            (GitHubRequest::Publish { latest, .. }, GitHubChange::Publish { draft }) => {
                api.publish(draft, *latest, &p.plan.commit)
            }
            _ => Err(bad()),
        }
    }
}

impl<'a> GitHub<'a> {
    fn new(
        session: &'a ForgeSession,
        repo: &ForgeRepository,
        cancel: &'a CancellationToken,
    ) -> Self {
        Self {
            session,
            base: session.prefix(repo),
            cancel,
            progress: None,
        }
    }
    fn get(&self, suffix: &str) -> Result<Json> {
        Ok(self.read(suffix)?.0)
    }
    fn read(&self, suffix: &str) -> Result<(Json, Vec<(String, String)>)> {
        self.session.request_content(
            "github-preview",
            "read_github_state",
            "GET",
            &format!("{}{suffix}", self.base),
            None,
            false,
            transport::Content::GitHub {
                status: 200,
                upload: None,
                progress: None,
            },
            self.cancel,
        )
    }
    fn write(
        &self,
        operation: &'static str,
        suffix: &str,
        body: Option<&str>,
        upload: Option<&Snapshot>,
    ) -> Result<Json> {
        let (method, status) = match operation {
            "actions-run" => ("POST", 200),
            "release-publish" => ("PATCH", 200),
            "release-create" | "release-upload" => ("POST", 201),
            _ => return fail(ForgeFailure::Unsupported),
        };
        Ok(self
            .session
            .request_content(
                operation,
                "write_github",
                method,
                &format!("{}{suffix}", self.base),
                body,
                true,
                transport::Content::GitHub {
                    status,
                    upload: upload.map(|s| &s.directory),
                    progress: self.progress,
                },
                self.cancel,
            )?
            .0)
    }
    fn safe_text(&self, value: &str) -> Result<()> {
        if value.contains('\0')
            || crate::scan_text_for_secret(value).is_some()
            || self
                .session
                .authorization
                .split_once(' ')
                .is_some_and(|(_, token)| !token.is_empty() && value.contains(token))
        {
            return Err(invalid(
                "GitHub text contains a possible credential or NUL. Remove it before previewing.",
            ));
        }
        Ok(())
    }
    fn plan(
        &self,
        repo: &ForgeRepository,
        request: &GitHubRequest,
        snapshot: Option<&Snapshot>,
    ) -> Result<GitHubPlan> {
        let project = self.get("")?;
        if !project
            .str("full_name")
            .is_some_and(|s| s.eq_ignore_ascii_case(repo.path()))
            || project.bool("archived") != Some(false)
            || project.bool("disabled") == Some(true)
        {
            return Err(invalid(
                "Expected an active GitHub repository with the requested owner and name.",
            ));
        }
        let repository_id = id(&project, "id")?;
        let private = project.bool("private").ok_or_else(bad)?;
        let (commit, tag_exists, change) = match request {
            GitHubRequest::Run {
                workflow,
                reference,
                inputs,
            } => self.workflow(workflow, reference, inputs)?,
            GitHubRequest::Create {
                tag,
                target,
                title,
                notes,
                ..
            } => self.new_draft(tag, target, title, notes)?,
            GitHubRequest::Upload { release_id, file } => {
                let file = match snapshot {
                    Some(s) => s.file.clone(),
                    None => GitHubFile::inspect(file, None, self.cancel)?,
                };
                self.safe_text(&file.name)?;
                let (draft, commit, exists) = self.draft(*release_id)?;
                if draft
                    .assets
                    .iter()
                    .any(|a| a.file.name.eq_ignore_ascii_case(&file.name))
                {
                    return Err(invalid(
                        "This draft already has an asset with that name. Rocket never replaces assets.",
                    ));
                }
                (commit, exists, GitHubChange::Upload { draft, file })
            }
            GitHubRequest::Publish { release_id, latest } => {
                let (draft, commit, exists) = self.draft(*release_id)?;
                if *latest && draft.prerelease {
                    return Err(invalid("A prerelease cannot be marked latest."));
                }
                (commit, exists, GitHubChange::Publish { draft })
            }
        };
        Ok(GitHubPlan {
            repository_id,
            private,
            commit,
            tag_exists,
            change,
        })
    }

    // The dispatch API takes a name, not a commit. Resolve both namespaces and
    // peel annotated tags so the user sees the actual commit that would run.
    fn reference(&self, kind: &str, name: &str) -> Result<Option<String>> {
        validate_branch(name)?;
        self.safe_text(name)?;
        let path = name.split('/').map(encode).collect::<Vec<_>>().join("/");
        let j = match self.get(&format!("/git/ref/{kind}/{path}")) {
            Err(Error::Forge(ForgeFailure::NotFound)) => return Ok(None),
            r => r?,
        };
        if j.str("ref") != Some(&format!("refs/{kind}/{name}")) {
            return Err(bad());
        }
        let mut current = j;
        for _ in 0..8 {
            let object = current.get("object").ok_or_else(bad)?;
            let oid = sha(object)?.to_owned();
            match object.str("type") {
                Some("commit") => return Ok(Some(oid)),
                Some("tag") if kind == "tags" => {
                    current = self.get(&format!("/git/tags/{oid}"))?;
                    if sha(&current)? != oid {
                        return Err(bad());
                    }
                }
                _ => return Err(bad()),
            }
        }
        Err(bad())
    }
    fn workflow(
        &self,
        workflow: &str,
        reference: &str,
        inputs: &BTreeMap<String, String>,
    ) -> Result<(String, bool, GitHubChange)> {
        let numeric = workflow
            .parse::<u64>()
            .ok()
            .filter(|id| *id > 0 && id.to_string() == workflow);
        let valid_file = |s: &str| {
            s.len() <= 255
                && !s.starts_with('.')
                && (s.ends_with(".yml") || s.ends_with(".yaml"))
                && s.bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"._-".contains(&b))
        };
        if numeric.is_none() && !valid_file(workflow) {
            return Err(invalid(
                "Choose a workflow filename (.yml or .yaml) or positive workflow ID.",
            ));
        }
        self.safe_text(workflow)?;
        if inputs.len() > 25 || input_json(inputs).len() > 65535 {
            return Err(invalid("Workflow inputs exceed 25 fields or 65535 bytes."));
        }
        for (k, v) in inputs {
            if k.is_empty()
                || !k
                    .bytes()
                    .all(|b| b.is_ascii_alphanumeric() || b"_-".contains(&b))
            {
                return Err(invalid(
                    "Use a workflow input name containing letters, digits, underscores or hyphens.",
                ));
            }
            self.safe_text(&format!("{k}={v}"))?;
        }
        let j = self.get(&format!("/actions/workflows/{}", encode(workflow)))?;
        let workflow_id = id(&j, "id")?;
        let path = j.str("path").ok_or_else(bad)?;
        self.safe_text(path)?;
        let file = path
            .strip_prefix(".github/workflows/")
            .filter(|s| valid_file(s))
            .ok_or_else(bad)?;
        if j.str("state") != Some("active")
            || !numeric.map_or(workflow == file, |n| n == workflow_id)
        {
            return Err(invalid(
                "The requested GitHub workflow is inactive or did not match.",
            ));
        }
        let tag = self.reference("tags", reference)?;
        let branch = self.reference("heads", reference)?;
        let (commit, is_tag) = match (tag, branch) {
            (Some(oid), None) => (oid, true),
            (None, Some(oid)) => (oid, false),
            _ => {
                return Err(invalid(
                    "Choose an existing branch or tag with an unambiguous name.",
                ));
            }
        };
        Ok((
            commit,
            is_tag,
            GitHubChange::Run {
                workflow_id,
                path: path.into(),
            },
        ))
    }
    fn run(
        &self,
        workflow_id: u64,
        reference: &str,
        inputs: &BTreeMap<String, String>,
        commit: &str,
    ) -> Result<GitHubResult> {
        let body = format!(
            r#"{{"ref":{},"inputs":{}}}"#,
            quote(reference),
            input_json(inputs)
        );
        let j = self.write(
            "actions-run",
            &format!("/actions/workflows/{workflow_id}/dispatches"),
            Some(&body),
            None,
        )?;
        let run_id = id(&j, "workflow_run_id").map_err(|_| unknown())?;
        let run = self
            .get(&format!("/actions/runs/{run_id}"))
            .map_err(|_| unknown())?;
        if run.u64("id") != Some(run_id)
            || run.u64("workflow_id") != Some(workflow_id)
            || run.str("head_sha") != Some(commit)
            || run.str("event") != Some("workflow_dispatch")
        {
            return Err(unknown());
        }
        Ok(GitHubResult::Run { run_id })
    }
}

fn input_json(inputs: &BTreeMap<String, String>) -> String {
    let pairs = inputs
        .iter()
        .map(|(k, v)| format!("{}:{}", quote(k), quote(v)))
        .collect::<Vec<_>>();
    format!("{{{}}}", pairs.join(","))
}
