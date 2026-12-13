use super::*;

pub(super) fn label(request: &GitHubRequest, mode: &WriteMode) -> &'static str {
    match (request, mode) {
        (GitHubRequest::Run { .. }, WriteMode::Preview) => "actions-run-preview",
        (GitHubRequest::Run { .. }, _) => "actions-run",
        (GitHubRequest::Create { .. }, WriteMode::Preview) => "release-create-preview",
        (GitHubRequest::Create { .. }, _) => "release-create",
        (GitHubRequest::Upload { .. }, WriteMode::Preview) => "release-upload-preview",
        (GitHubRequest::Upload { .. }, _) => "release-upload",
        (GitHubRequest::Publish { .. }, WriteMode::Preview) => "release-publish-preview",
        (GitHubRequest::Publish { .. }, _) => "release-publish",
    }
}

pub(super) fn read_notes(path: &Path) -> Result<String> {
    let bad = || invalid("Use a regular UTF-8 release notes file up to 125000 bytes.");
    let meta = std::fs::symlink_metadata(path).map_err(|_| bad())?;
    if !meta.is_file() || meta.len() > 125000 {
        return Err(bad());
    }
    let mut notes = String::new();
    std::fs::File::open(path)
        .map_err(|_| bad())?
        .take(125001)
        .read_to_string(&mut notes)
        .map_err(|_| bad())?;
    if notes.len() > 125000 {
        return Err(bad());
    }
    Ok(notes)
}

fn file(f: &GitHubFile) -> Value {
    json!({"name":f.name,"size":f.size,"sha256":f.sha256})
}
fn asset(a: &GitHubAsset) -> Value {
    let mut v = file(&a.file);
    v["id"] = json!(a.id);
    v["label"] = json!(a.label);
    v
}
fn draft(d: &GitHubDraft) -> Value {
    json!({"release_id":d.id,"tag":d.tag,"target":d.target,"title":d.title,"notes":d.notes,
        "prerelease":d.prerelease,"draft":true,"assets":d.assets.iter().map(asset).collect::<Vec<_>>()})
}

pub(super) fn preview(repository: &str, request: &GitHubRequest, p: &GitHubPreview) -> Value {
    let plan = p.plan();
    let mut data = match (request, &plan.change) {
        (
            GitHubRequest::Run {
                reference, inputs, ..
            },
            GitHubChange::Run { workflow_id, path },
        ) => json!({"workflow_id":workflow_id,"workflow":path,"ref":reference,"inputs":inputs,
                "workflow_url":format!("https://github.com/{repository}/blob/{}/{path}",plan.commit),
                "ref_type":if plan.tag_exists {"tag"} else {"branch"}}),
        (
            GitHubRequest::Create {
                tag,
                target,
                title,
                notes,
                prerelease,
            },
            GitHubChange::Create,
        ) => {
            json!({"tag":tag,"target":target,"title":title,"notes":notes,"draft":true,"prerelease":prerelease})
        }
        (_, GitHubChange::Upload { draft: d, file: f }) => {
            let mut v = draft(d);
            v["upload"] = file(f);
            v
        }
        (GitHubRequest::Publish { latest, .. }, GitHubChange::Publish { draft: d }) => {
            let mut v = draft(d);
            v["publish"] = json!(true);
            v["make_latest"] = json!(latest);
            v
        }
        _ => unreachable!("preview matches its request"),
    };
    data["repository"] = json!(repository);
    data["repository_id"] = json!(plan.repository_id);
    data["private"] = json!(plan.private);
    data["commit"] = json!(plan.commit);
    if !matches!(request, GitHubRequest::Run { .. }) {
        data["tag_exists"] = json!(plan.tag_exists);
    }
    data["review_sha256"] = json!(p.review_digest());
    data
}

pub(super) fn result(repository: &str, result: GitHubResult) -> Value {
    match result {
        GitHubResult::Run { run_id } => {
            json!({"run_id":run_id,"url":format!("https://github.com/{repository}/actions/runs/{run_id}")})
        }
        GitHubResult::Created { release_id } => json!({"release_id":release_id,"draft":true}),
        GitHubResult::Uploaded { asset: a } => json!({"asset":asset(&a)}),
        GitHubResult::Published { release_id } => json!({"release_id":release_id,"draft":false}),
    }
}
