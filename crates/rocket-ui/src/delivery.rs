//! GitHub Actions and Releases share the CLI's one-use review protocol.
//! Only an explicit connection can write. A remembered CI login can browse.
use crate::{
    actions::{self, ActionsIntent},
    app::{Intent, Rocket, Tab, UiControl, View},
    backend::Backend,
    i18n::tr,
    pages::{self, control},
    style::*,
};
use eframe::egui::*;
use rocket_git::*;
use std::{
    collections::{BTreeMap, HashMap},
    path::{Path, PathBuf},
    sync::{Arc, mpsc},
    time::Duration,
};

mod view;
pub(crate) use view::{releases, workflow};

#[derive(Default)]
pub(crate) struct State {
    scope: Option<(ForgeRepository, Arc<ForgeSession>)>,
    live: bool,
    workflow: Panel,
    workflows: Vec<GitHubWorkflow>,
    inputs: String,
    release: Panel,
    releases: Vec<GitHubRelease>,
    page: usize,
    more: bool,
    selected: Option<u64>,
    focused: bool,
    latest: bool,
}

#[derive(Default)]
struct Panel {
    form: Option<GitHubRequest>,
    preview: Option<Box<GitHubPreview>>,
    next: Option<Command>,
    read: Option<ReadTask<Reply>>,
    write: Option<WriteTask<GitHubResult>>,
    progress: Option<mpsc::Receiver<GitHubUploadProgress>>,
    stage: Option<GitHubUploadProgress>,
    stopping: bool,
    error: Option<String>,
    success: Option<String>,
}

enum Command {
    Workflows,
    Releases(usize),
    Preview,
    Confirm,
}

enum Fetch {
    Workflows,
    Releases(usize),
    Preview(GitHubRequest),
}

enum Reply {
    Workflows(Vec<GitHubWorkflow>),
    Releases(usize, Vec<GitHubRelease>, bool),
    Preview(Box<GitHubPreview>),
}

impl Panel {
    fn busy(&self) -> bool {
        self.read.is_some() || self.write.is_some() || self.next.is_some()
    }

    fn ask(&mut self, ui: &Ui, command: Command) {
        if !self.busy() {
            self.next = Some(command);
            self.error = None;
            self.success = None;
            ui.ctx().request_repaint();
        }
    }

    fn edit(&mut self, request: GitHubRequest) {
        *self = Self {
            form: Some(request),
            ..Default::default()
        };
    }

    fn start(
        &mut self,
        ctx: &Context,
        backend: Backend,
        session: Arc<ForgeSession>,
        repo: ForgeRepository,
        input: &str,
        live: bool,
    ) -> Result<()> {
        let Some(command) = self.next.take() else { return Ok(()) };
        if self.write.is_some() || self.read.is_some() {
            return Ok(());
        }
        let task = match command {
            Command::Confirm if live => {
                let Some(preview) = self.preview.take() else {
                    return Ok(());
                };
                let progress = matches!(preview.request(), GitHubRequest::Upload { .. }).then(|| {
                    let (tx, rx) = mpsc::sync_channel(32);
                    self.progress = Some(rx);
                    tx
                });
                self.stage = None;
                self.write = Some(WriteTask::spawn(move |cancel| {
                    backend.forge_request("github-submit", &session, |s| {
                        s.submit_github_with_progress(*preview, &cancel, progress.as_ref())
                    })
                })?);
                return Ok(());
            }
            Command::Preview if live => {
                let Some(mut request) = self.form.clone() else {
                    return Ok(());
                };
                if let GitHubRequest::Run { inputs, .. } = &mut request {
                    *inputs = match workflow_inputs(input) {
                        Ok(v) => v,
                        Err(message) => {
                            self.error = Some(message.into());
                            return Ok(());
                        }
                    };
                }
                Fetch::Preview(request)
            }
            Command::Confirm | Command::Preview => return Ok(()),
            Command::Releases(page) => Fetch::Releases(page),
            Command::Workflows => Fetch::Workflows,
        };
        self.read = Some(crate::read_task::spawn(ctx, move |cancel| {
            backend.forge_request("github-review", &session, |s| match task {
                Fetch::Workflows => s.github_workflows(&repo, &cancel).map(Reply::Workflows),
                Fetch::Releases(page) => {
                    let (rows, more) = s.github_releases(&repo, page, &cancel)?;
                    Ok(Reply::Releases(page, rows, more))
                }
                Fetch::Preview(request) => s
                    .preview_github(&repo, &request, &cancel)
                    .map(Box::new)
                    .map(Reply::Preview),
            })
        })?);
        Ok(())
    }

    fn poll_read(&mut self) -> Option<Reply> {
        let result = self.read.as_mut()?.try_finish()?;
        self.read = None;
        match result {
            Ok(Reply::Preview(preview)) => self.preview = Some(preview),
            Ok(reply) => return Some(reply),
            Err(error) => self.error = Some(actions::failure_text(&error)),
        }
        None
    }

    fn poll_write(&mut self, ctx: &Context) -> Option<GitHubResult> {
        let task = self.write.as_mut()?;
        if let Some(stage) = self.progress.as_ref().and_then(|rx| rx.try_iter().last()) {
            self.stage = Some(stage);
        }
        let Some(result) = task.try_finish() else {
            ctx.request_repaint_after(Duration::from_millis(100));
            return None;
        };
        self.write = None;
        self.progress = None;
        self.stage = None;
        self.stopping = false;
        match result {
            Ok(result) => {
                self.form = None;
                Some(result)
            }
            Err(error) => {
                // A failed submit always consumes the preview. In particular an
                // unknown outcome must never trigger a retry.
                self.error = Some(actions::failure_text(&error));
                None
            }
        }
    }
}

fn workflow_inputs(text: &str) -> std::result::Result<BTreeMap<String, String>, &'static str> {
    let mut inputs = BTreeMap::new();
    for line in text.lines().filter(|line| !line.trim().is_empty()) {
        if let Some((name, value)) = line.split_once('=')
            && !name.trim().is_empty()
            && inputs.insert(name.trim().to_owned(), value.to_owned()).is_none()
        {
            continue;
        }
        return Err(tr("Use one NAME=value per line with unique names."));
    }
    Ok(inputs)
}

impl State {
    pub(crate) fn sending(&self) -> bool {
        self.release.write.is_some() || self.workflow.write.is_some()
    }
    pub(crate) fn has_draft(&self) -> bool {
        self.release.write.is_none()
            && matches!(&self.release.form, Some(GitHubRequest::Create { tag, title, notes, .. }) if !tag.is_empty() || !title.is_empty() || !notes.is_empty())
    }
    pub(crate) fn running_workflow(&self) -> bool {
        self.workflow.form.is_some()
    }
    pub(crate) fn asset_path(&self) -> Option<&Path> {
        match &self.release.form {
            Some(GitHubRequest::Upload { file, .. }) if !self.release.busy() && self.release.preview.is_none() => {
                Some(file)
            }
            _ => None,
        }
    }
    pub(crate) fn pick_asset(&mut self, path: &Path) {
        if self.asset_path().is_some()
            && let Some(GitHubRequest::Upload { file, .. }) = &mut self.release.form
        {
            *file = path.to_owned();
            self.release.error = None;
        }
    }

    fn finish(&mut self, ctx: &Context, actions: &mut actions::State) {
        if let Some(Reply::Workflows(rows)) = self.workflow.poll_read() {
            self.workflows = rows;
        }
        if let Some(Reply::Releases(page, rows, more)) = self.release.poll_read() {
            self.page = page;
            self.more = more;
            self.releases = rows;
            if !self.releases.iter().any(|r| Some(r.id) == self.selected) {
                self.selected = self.releases.first().map(|r| r.id);
                self.latest = false;
                self.focused = false;
            }
        }
        if let Some(GitHubResult::Run { run_id }) = self.workflow.poll_write(ctx) {
            self.workflow.success = Some(format!("{} #{run_id}", tr("Workflow started")));
            self.inputs.clear();
            actions.refresh();
            actions.rerun_started();
        }
        if let Some(result) = self.release.poll_write(ctx) {
            let mut page = self.page.max(1);
            let message = match result {
                GitHubResult::Created { release_id } => {
                    self.selected = Some(release_id);
                    self.focused = true;
                    page = 1;
                    format!("{} #{release_id}", tr("Draft created"))
                }
                GitHubResult::Uploaded { asset } => format!(
                    "{} · {} · SHA-256 {}",
                    tr("Verified"),
                    asset.file.name,
                    asset.file.sha256
                ),
                GitHubResult::Published { release_id } => format!("{} #{release_id}", tr("Release published")),
                GitHubResult::Run { .. } => unreachable!(),
            };
            self.release.success = Some(message);
            self.latest = false;
            self.releases.clear();
            self.release.next = Some(Command::Releases(page));
        }
    }
}

impl Rocket {
    pub(crate) fn poll_delivery(&mut self, ctx: &Context) {
        let enabled = self.forge.enabled && !self.forge.account_check_only && self.forge.publish_check.is_none();
        let visible = self.page().is_none() && !self.quitting;
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let preview = tab.is_preview();
            let state = &mut tab.delivery;
            let was_sending = state.sending();
            state.finish(ctx, &mut tab.actions);
            let scope = tab.ci.repository.as_ref().zip(tab.ci.session()).filter(|(r, _)| {
                enabled
                    && r.config().provider() == ForgeProvider::GitHub
                    && r.config().fixture_port() == self.forge.fixture
            });
            let same =
                matches!((&state.scope, scope), (Some((old, a)), Some((new, b))) if old == new && Arc::ptr_eq(a, b));
            if !same && state.scope.is_some() {
                // Never apply a late reply, file choice or preview to a new login or remote.
                if state.sending() {
                    state.live = false;
                    continue;
                }
                if was_sending {
                    // The account changed while sending. Keep the result visible,
                    // but never retain this account's data in the new view.
                    for panel in [&state.workflow, &state.release] {
                        if let Some(result) = panel.error.as_ref().or(panel.success.as_ref()) {
                            self.notice = Some(result.clone());
                        }
                    }
                }
                *state = State::default();
            }
            let Some((repo, session)) = scope else { continue };
            let live = self.forge.session.as_ref().is_some_and(|s| Arc::ptr_eq(s, session));
            if state.live && !live {
                state.workflow.preview = None;
                state.release.preview = None;
                state.workflow.read = None;
                state.release.read = None;
            }
            state.live = live;
            if !visible || i != self.active || !matches!(tab.view, View::Actions | View::Releases) || preview {
                continue;
            }
            let Some(backend) = self.backend.clone() else { continue };
            state.scope.get_or_insert_with(|| (repo.clone(), session.clone()));
            let panel = if tab.view == View::Actions {
                &mut state.workflow
            } else {
                if state.page == 0
                    && !state.release.busy()
                    && state.release.error.is_none()
                    && state.release.form.is_none()
                {
                    state.release.next = Some(Command::Releases(1));
                }
                &mut state.release
            };
            if panel.next.is_some()
                && let Err(error) = panel.start(ctx, backend, session.clone(), repo.clone(), &state.inputs, live)
            {
                panel.error = Some(actions::failure_text(&error));
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn workflow_fields_preserve_values_and_refuse_ambiguous_lines() {
        let fields = workflow_inputs("checks=followups\r\n\nargs=a=b \r\nempty=").unwrap();
        assert_eq!(fields["args"], "a=b ");
        assert_eq!(fields["empty"], "");
        for invalid in ["=value", "a=b\na=c", "a=b\n a =d", "name"] {
            assert!(workflow_inputs(invalid).is_err());
        }
    }

    #[test]
    fn file_choice_cannot_replace_a_file_under_review() {
        let mut state = State::default();
        state.release.edit(GitHubRequest::Upload {
            release_id: 3,
            file: "one.zip".into(),
        });
        state.release.next = Some(Command::Preview);
        state.pick_asset(Path::new("two.zip"));
        assert_eq!(state.asset_path(), None);
        state.release.next = None;
        assert_eq!(state.asset_path(), Some(Path::new("one.zip")));
        state.pick_asset(Path::new("three.zip"));
        assert_eq!(state.asset_path(), Some(Path::new("three.zip")));
    }
}
