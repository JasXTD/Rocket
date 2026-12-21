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
    time::{Duration, Instant},
};

mod form;
mod notes;
mod review;
mod view;
pub(crate) use view::{releases, workflow, workflow_review};

/// How long a finished upload's row keeps its check mark.
const UPLOADED_FOR: Duration = Duration::from_secs(4);

#[derive(Default)]
pub(crate) struct State {
    scope: Option<(ForgeRepository, Arc<ForgeSession>)>,
    live: bool,
    /// What stands between the page and the releases, as Actions reads it.
    reach: Option<actions::Reach>,
    workflow: Panel,
    workflows: Vec<GitHubWorkflow>,
    inputs: String,
    /// The review or write of a release: a new draft, a file or publishing.
    release: Panel,
    /// The New draft form. It stays while other releases are looked at, until Cancel
    /// or Create draft.
    draft: Option<Draft>,
    /// In-memory only, scoped to this tab, verified GitHub login and repository.
    /// Never keep a session, preview or pending request here.
    saved_drafts: Vec<(ForgeRepository, String, Draft)>,
    /// The details pane shows the New draft form.
    drafting: bool,
    /// Generate from changes was clicked; the read starts with the next poll.
    generate_want: bool,
    /// The notes being generated, for this tag and target.
    generate: Option<(String, String, ReadTask<GitHubGeneratedNotes>)>,
    generate_error: Option<String>,
    /// The notes show formatted instead of as typed.
    notes_preview: bool,
    releases: Vec<GitHubRelease>,
    list: Option<(usize, ReadTask<Listing>)>,
    /// The page of releases to read next: 1 reads the newest again.
    want: Option<usize>,
    pages: usize,
    more: bool,
    /// GitHub's latest release.
    latest: Option<u64>,
    /// Finished list reads, for the first read's placeholder rows.
    reads: u64,
    list_error: Option<String>,
    show: Show,
    selected: Option<u64>,
    /// Narrow window: the selected release shows instead of the list.
    focused: bool,
    /// "Make it the latest release" for the selected draft.
    make_latest: bool,
    /// The draft a file is being chosen for.
    upload_for: Option<u64>,
    /// The last file chosen: the next choice starts in its folder.
    last_asset: Option<PathBuf>,
    /// The upload running in its file row: draft, file name and size.
    uploading: Option<(u64, String, u64)>,
    /// A finished upload's row, marked for a while: its draft and the file GitHub checked.
    uploaded: Option<(u64, GitHubFile, Instant)>,
    /// What publishing did, in its release's card until closed.
    published: Option<Published>,
    /// When a link was copied, so Copy link says it did.
    copied: Option<Instant>,
}

/// The New draft form.
#[derive(Clone, Debug, Default)]
struct Draft {
    tag: String,
    target: String,
    initial_target: String,
    title: String,
    notes: String,
    /// Keep the last untouched generated text with the draft across reconnects.
    generated: Option<String>,
    prerelease: bool,
}

impl Draft {
    fn has_text(&self) -> bool {
        self.prerelease || self.target != self.initial_target
            || !self.tag.is_empty() || !self.title.is_empty() || !self.notes.is_empty()
    }
    fn request(&self) -> GitHubRequest {
        GitHubRequest::Create {
            tag: self.tag.trim().to_owned(),
            target: self.target.clone(),
            title: self.title.trim().to_owned(),
            notes: self.notes.clone(),
            prerelease: self.prerelease,
        }
    }
}

struct Published {
    release: u64,
    tag: String,
    latest: bool,
}

/// Which loaded releases the list shows.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
enum Show {
    #[default]
    All,
    Drafts,
    Prereleases,
}
impl Show {
    fn includes(self, r: &GitHubRelease) -> bool {
        match self {
            Self::All => true,
            Self::Drafts => r.draft,
            Self::Prereleases => r.prerelease,
        }
    }
}

struct Listing {
    releases: Vec<GitHubRelease>,
    more: bool,
    /// Read with the newest page only.
    latest: Option<Option<u64>>,
}

#[derive(Default)]
struct Panel {
    /// The request reviewed and sent. For a workflow it is also the form being edited.
    form: Option<GitHubRequest>,
    /// The review dialog shows: checking, the preview, its expiry or what went wrong.
    reviewing: bool,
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
    Preview,
    Confirm,
}

enum Fetch {
    Workflows,
    Preview(GitHubRequest),
}

enum Reply {
    Workflows(Vec<GitHubWorkflow>),
    Preview(Box<GitHubPreview>),
}

impl Panel {
    fn busy(&self) -> bool {
        self.read.is_some() || self.write.is_some() || self.next.is_some()
    }

    fn ask(&mut self, ctx: &Context, command: Command) {
        if !self.busy() {
            if matches!(command, Command::Preview) {
                self.reviewing = true;
                self.preview = None;
            }
            self.next = Some(command);
            self.error = None;
            self.success = None;
            ctx.request_repaint();
        }
    }

    fn edit(&mut self, request: GitHubRequest) {
        *self = Self {
            form: Some(request),
            ..Default::default()
        };
    }

    /// Whether the request being sent is a file, which shows in its row, not the dialog.
    fn uploading(&self) -> bool {
        self.write.is_some() && matches!(self.form, Some(GitHubRequest::Upload { .. }))
    }

    /// The review dialog shows.
    fn dialog(&self) -> bool {
        self.reviewing && self.form.is_some() && !self.uploading()
    }

    /// Close the review: what was read for it is dropped, the form stays.
    fn close_review(&mut self) {
        if self.write.is_none() {
            if let Some(task) = self.read.take() {
                task.cancel();
            }
            self.next = None;
            self.reviewing = false;
            self.preview = None;
            self.error = None;
        }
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
                let upload = matches!(preview.request(), GitHubRequest::Upload { .. });
                let progress = upload.then(|| {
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
                // A file uploads in its row; the dialog closes once that runs, and shows
                // why if it could not start.
                if upload {
                    self.reviewing = false;
                }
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
            Command::Workflows => Fetch::Workflows,
        };
        self.read = Some(crate::read_task::spawn(ctx, move |cancel| {
            backend.forge_request("github-review", &session, |s| match task {
                Fetch::Workflows => s.github_workflows(&repo, &cancel).map(Reply::Workflows),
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
            // A review closed meanwhile keeps nothing it read.
            Ok(Reply::Preview(preview)) if self.reviewing => self.preview = Some(preview),
            Ok(Reply::Preview(_)) => {}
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
        let stopped = std::mem::take(&mut self.stopping);
        match result {
            Ok(result) => {
                self.reviewing = false;
                // A workflow's form closes once it ran; a release's request is done.
                self.form = None;
                Some(result)
            }
            // Stopped before anything was sent: nothing to report. A request already
            // under way that stops ends in an unknown outcome, reported below.
            Err(Error::Cancelled) if stopped => {
                self.reviewing = false;
                None
            }
            Err(error) => {
                // A failed submit always consumes the preview. In particular an
                // unknown outcome must never trigger a retry. The dialog says what
                // happened, also for a file whose row showed its upload.
                self.reviewing = true;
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
        !self.saved_drafts.is_empty()
            || (self.release.write.is_none() && self.draft.as_ref().is_some_and(Draft::has_text))
    }

    fn leave_scope(&mut self, repo: ForgeRepository, login: &str) -> bool {
        let draft = self.draft.take().filter(Draft::has_text);
        let kept = draft.is_some();
        if let Some(draft) = draft {
            self.saved_drafts.push((repo, login.to_owned(), draft));
        }
        *self = Self {
            reach: self.reach.take(),
            saved_drafts: std::mem::take(&mut self.saved_drafts),
            ..Self::default()
        };
        kept
    }

    fn resume_draft(&mut self, repo: &ForgeRepository, login: &str) {
        if self.live && self.draft.is_none()
            && let Some(index) = self.saved_drafts.iter().position(|(r, user, _)| r == repo && user == login)
        {
            self.draft = Some(self.saved_drafts.swap_remove(index).2);
            self.drafting = true;
            self.focused = true;
        }
    }
    pub(crate) fn running_workflow(&self) -> bool {
        self.workflow.form.is_some()
    }
    /// Whether this view's review dialog shows, which keeps menus and shortcuts away.
    pub(crate) fn reviewing(&self, view: View) -> bool {
        match view {
            View::Releases => self.release.dialog(),
            View::Actions => self.workflow.dialog(),
            _ => false,
        }
    }
    /// Where the file picker starts while Add file waits for a file.
    pub(crate) fn asset_path(&self) -> Option<&Path> {
        let idle = !self.release.busy() && !self.release.reviewing;
        (self.upload_for.is_some() && idle).then(|| self.last_asset.as_deref().unwrap_or(Path::new("")))
    }
    /// The file chosen for Add file: its review starts. Ignored once another review
    /// or write began, so a late choice never replaces a file under review, and after
    /// the connection that could upload it is gone.
    pub(crate) fn pick_asset(&mut self, path: &Path) {
        if self.asset_path().is_none() || !self.live {
            self.upload_for = None;
            return;
        }
        let Some(release_id) = self.upload_for.take() else { return };
        self.last_asset = Some(path.to_owned());
        self.release.edit(GitHubRequest::Upload {
            release_id,
            file: path.to_owned(),
        });
        self.release.reviewing = true;
        self.release.next = Some(Command::Preview);
    }

    /// Start or continue the New draft form.
    fn new_draft(&mut self, target: Option<String>) {
        if self.draft.is_none() {
            let target = target.unwrap_or_default();
            self.draft = Some(Draft {
                initial_target: target.clone(),
                target,
                ..Default::default()
            });
            self.generate = None;
            self.generate_error = None;
            self.notes_preview = false;
        }
        self.drafting = true;
        self.focused = true;
    }

    fn select(&mut self, id: u64) {
        if self.selected != Some(id) {
            self.selected = Some(id);
            self.make_latest = true;
        }
        self.drafting = false;
        self.focused = true;
    }

    fn selected_release(&self) -> Option<&GitHubRelease> {
        self.releases.iter().find(|r| Some(r.id) == self.selected)
    }

    /// The latest release's tag, when the list has it.
    fn latest_tag(&self) -> Option<&str> {
        let id = self.latest?;
        self.releases.iter().find(|r| r.id == id).map(|r| r.tag.as_str())
    }

    fn take_list(&mut self, page: usize, listing: Listing) {
        self.list_error = None;
        self.reads += 1;
        self.more = listing.more;
        self.pages = page;
        if let Some(latest) = listing.latest {
            self.latest = latest;
        }
        if page == 1 {
            self.releases = listing.releases;
        } else {
            for release in listing.releases {
                match self.releases.iter_mut().find(|r| r.id == release.id) {
                    Some(r) => *r = release,
                    None => self.releases.push(release),
                }
            }
        }
        if self.selected_release().is_none() {
            self.selected = self.releases.first().map(|r| r.id);
            self.make_latest = true;
            self.focused = self.focused && self.drafting;
        }
        if self.published.as_ref().is_some_and(|p| !self.releases.iter().any(|r| r.id == p.release)) {
            self.published = None;
        }
    }

    fn finish(&mut self, ctx: &Context, actions: &mut actions::State) {
        if let Some((page, task)) = &mut self.list
            && let Some(result) = task.try_finish()
        {
            let page = *page;
            self.list = None;
            match result {
                Ok(listing) => self.take_list(page, listing),
                Err(Error::Cancelled) => {}
                Err(error) => self.list_error = Some(actions::failure_text(&error)),
            }
        }
        let generated = match &mut self.generate {
            Some((_, _, task)) => task.try_finish(),
            None => None,
        };
        if let Some(result) = generated
            && let Some((tag, target, _)) = self.generate.take()
        {
            match result {
                // Notes for another tag or branch than the form shows now are dropped.
                Ok(generated) => {
                    if let Some(draft) = self.draft.as_mut().filter(|d| d.tag.trim() == tag && d.target == target) {
                        if draft.title.trim().is_empty() {
                            draft.title = generated.title;
                        }
                        // Notes written by hand stay, GitHub's follow them; notes GitHub
                        // wrote before and nobody changed are replaced.
                        let untouched = draft.notes.trim().is_empty() || draft.generated.as_deref() == Some(draft.notes.as_str());
                        if untouched {
                            draft.notes = generated.notes.clone();
                        } else {
                            draft.notes = format!("{}\n\n{}", draft.notes.trim_end(), generated.notes);
                        }
                        draft.generated = untouched.then_some(generated.notes);
                    }
                }
                Err(Error::Cancelled) => {}
                Err(error) => self.generate_error = Some(actions::failure_text(&error)),
            }
        }
        if let Some(Reply::Workflows(rows)) = self.workflow.poll_read() {
            self.workflows = rows;
        }
        // A release review reads only its preview, which stays on the panel.
        let _ = self.release.poll_read();
        if let Some(GitHubResult::Run { run_id }) = self.workflow.poll_write(ctx) {
            self.workflow.success = Some(format!("{} #{run_id}", tr("Workflow started")));
            self.inputs.clear();
            actions.refresh();
            actions.rerun_started();
        }
        let request = self.release.form.clone();
        if let Some(result) = self.release.poll_write(ctx) {
            // The page shows each result in place. `success` keeps a line for the notice
            // the app gives when the account or remote changed while this was sent.
            let tag_of = |id: u64| self.releases.iter().find(|r| r.id == id).map(|r| r.tag.clone());
            match (result, request) {
                (GitHubResult::Created { release_id }, request) => {
                    if let Some(GitHubRequest::Create { tag, .. }) = request {
                        self.release.success = Some(format!("{} · {tag}", tr("Draft created")));
                    }
                    self.draft = None;
                    self.select(release_id);
                    self.focused = true;
                }
                (GitHubResult::Uploaded { asset }, Some(GitHubRequest::Upload { release_id, .. })) => {
                    self.release.success = Some(format!("{} · {}", tr("Verified"), asset.file.name));
                    self.uploaded = Some((release_id, asset.file, Instant::now()));
                }
                (GitHubResult::Published { release_id }, Some(GitHubRequest::Publish { latest, .. })) => {
                    let tag = tag_of(release_id);
                    if let Some(tag) = &tag {
                        self.release.success = Some(format!("{} · {tag}", tr("Release published")));
                    }
                    self.published = tag.map(|tag| Published { release: release_id, tag, latest });
                }
                _ => {}
            }
            // A read begun before this write can't hold its result, and would move the
            // selection off a new draft: read again from the newest.
            if let Some((_, task)) = self.list.take() {
                task.cancel();
            }
            self.want = Some(1);
        }
        // Confirm asks first and the write starts with the next poll: keep the row till then.
        if !self.release.busy() {
            self.uploading = None;
        }
        if self.uploaded.as_ref().is_some_and(|(_, _, at)| at.elapsed() >= UPLOADED_FOR) {
            self.uploaded = None;
        }
    }
}

impl Rocket {
    /// Whether the active tab's review dialog for a release or a workflow shows.
    pub(crate) fn delivery_review_open(&self) -> bool {
        self.tab().is_some_and(|t| t.delivery.reviewing(t.view))
    }

    pub(crate) fn poll_delivery(&mut self, ctx: &Context) {
        let enabled = self.forge.enabled && !self.forge.account_check_only && self.forge.publish_check.is_none();
        let visible = self.page().is_none() && !self.quitting;
        // Releases says why it can't list, as Actions does; read only for the page showing.
        let reach = self
            .tabs
            .get(self.active)
            .filter(|t| t.view == View::Releases)
            .map(|t| self.actions_reach(t));
        for (i, tab) in self.tabs.iter_mut().enumerate() {
            let preview = tab.is_preview();
            let state = &mut tab.delivery;
            if i == self.active
                && let Some(reach) = &reach
            {
                state.reach = Some(reach.clone());
            }
            let was_sending = state.sending();
            state.finish(ctx, &mut tab.actions);
            let scope = tab.ci.repository.as_ref().zip(tab.ci.session()).filter(|(r, _)| {
                enabled
                    && r.config().provider() == ForgeProvider::GitHub
                    && r.config().fixture_port() == self.forge.fixture
            });
            let live = scope.is_some_and(|(_, session)| self.forge.session.as_ref().is_some_and(|s| Arc::ptr_eq(s, session)));
            let same =
                matches!((&state.scope, scope), (Some((old, a)), Some((new, b))) if old == new && Arc::ptr_eq(a, b));
            if (!same || (!live && (state.live || state.draft.is_some()))) && state.scope.is_some() {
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
                let (old_repo, old_session) = state.scope.take().expect("checked above");
                if state.leave_scope(old_repo, old_session.login()) && self.notice.is_none() {
                    self.notice = Some(tr("Release draft kept in this tab. Reconnect to the same account and repository to resume it.").into());
                }
            }
            let Some((repo, session)) = scope else { continue };
            state.live = live;
            if !visible || i != self.active || !matches!(tab.view, View::Actions | View::Releases) || preview {
                continue;
            }
            let Some(backend) = self.backend.clone() else { continue };
            state.scope.get_or_insert_with(|| (repo.clone(), session.clone()));
            if tab.view == View::Releases {
                state.resume_draft(repo, session.login());
                // The first time the page shows, it reads the newest releases.
                if state.reads == 0 && state.list.is_none() && state.list_error.is_none() && state.want.is_none() {
                    state.want = Some(1);
                }
                if std::mem::take(&mut state.generate_want)
                    && live
                    && state.generate.is_none()
                    && let Some(draft) = &state.draft
                {
                    let (r, s, b) = (repo.clone(), session.clone(), backend.clone());
                    let (tag, target) = (draft.tag.trim().to_owned(), draft.target.clone());
                    let asked = (tag.clone(), target.clone());
                    match crate::read_task::spawn(ctx, move |cancel| {
                        b.forge_request("github-review", &s, |s| s.github_release_notes(&r, &tag, &target, &cancel))
                    }) {
                        Ok(task) => state.generate = Some((asked.0, asked.1, task)),
                        Err(error) => state.generate_error = Some(actions::failure_text(&error)),
                    }
                }
                if state.list.is_none()
                    && let Some(page) = state.want.take()
                {
                    let (r, s, b) = (repo.clone(), session.clone(), backend.clone());
                    match crate::read_task::spawn(ctx, move |cancel| {
                        b.forge_request("github-review", &s, |s| {
                            let (releases, more) = s.github_releases(&r, page, &cancel)?;
                            let latest = if page == 1 { Some(s.github_latest_release(&r, &cancel)?) } else { None };
                            Ok(Listing { releases, more, latest })
                        })
                    }) {
                        Ok(task) => state.list = Some((page, task)),
                        Err(error) => state.list_error = Some(actions::failure_text(&error)),
                    }
                }
            }
            let panel = if tab.view == View::Actions {
                &mut state.workflow
            } else {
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

    fn listed(id: u64, draft: bool) -> GitHubRelease {
        GitHubRelease {
            id,
            tag: format!("v{id}"),
            target: String::new(),
            title: String::new(),
            notes: String::new(),
            draft,
            prerelease: false,
            created: None,
            published: None,
            author: None,
            link: None,
            assets: Vec::new(),
        }
    }

    fn ids(state: &State) -> Vec<u64> {
        state.releases.iter().map(|r| r.id).collect()
    }

    #[test]
    fn load_more_adds_a_page_and_a_refresh_starts_the_list_again() {
        let mut s = State::default();
        s.take_list(1, Listing { releases: vec![listed(3, true), listed(2, false)], more: true, latest: Some(Some(2)) });
        // The newest is chosen, ticked to become the latest release.
        assert_eq!((s.selected, s.make_latest, s.latest_tag()), (Some(3), true, Some("v2")));
        s.make_latest = false;
        s.take_list(2, Listing { releases: vec![listed(1, false), listed(2, false)], more: false, latest: None });
        assert_eq!(ids(&s), [3, 2, 1]);
        assert_eq!((s.pages, s.more, s.latest), (2, false, Some(2)), "a later page keeps the latest release");
        assert_eq!((s.selected, s.make_latest), (Some(3), false), "the choice stays with its draft");
        // Page 1 again replaces the list; a release that is gone moves the selection.
        s.take_list(1, Listing { releases: vec![listed(2, false)], more: false, latest: Some(None) });
        assert_eq!(ids(&s), [2]);
        assert_eq!((s.selected, s.latest, s.make_latest), (Some(2), None, true));
        assert_eq!(s.reads, 3);
    }

    #[test]
    fn the_filters_show_drafts_and_pre_releases() {
        let mut pre = listed(5, false);
        pre.prerelease = true;
        let all = [listed(6, true), pre, listed(4, false)];
        let shown = |show: Show| all.iter().filter(|r| show.includes(r)).map(|r| r.id).collect::<Vec<_>>();
        assert_eq!((shown(Show::All), shown(Show::Drafts), shown(Show::Prereleases)), (vec![6, 5, 4], vec![6], vec![5]));
    }

    #[test]
    fn release_drafts_survive_disconnect_but_reviews_and_other_logins_cannot_reuse_them() {
        let config = ForgeConfig::new(ForgeProvider::GitHub, "https://github.com").unwrap();
        let repo = ForgeRepository::new(config.clone(), "team/one").unwrap();
        let other = ForgeRepository::new(config, "team/two").unwrap();
        let mut state = State { live: true, ..Default::default() };
        state.new_draft(Some("main".into()));
        let draft = state.draft.as_mut().unwrap();
        draft.notes = "unpublished notes".into();
        draft.tag = "v1".into();
        state.release.edit(draft.request());
        state.release.ask(&Context::default(), Command::Preview);
        assert!(state.leave_scope(repo.clone(), "author"));
        assert!(state.has_draft() && !state.reviewing(View::Releases));
        assert!(state.release.form.is_none() && state.release.next.is_none());
        state.resume_draft(&repo, "author"); // remembered read-only account
        assert!(state.draft.is_none());
        state.live = true;
        state.resume_draft(&other, "author");
        state.resume_draft(&repo, "someone-else");
        assert!(state.draft.is_none());
        state.new_draft(None);
        state.draft.as_mut().unwrap().notes = "other notes".into();
        assert!(state.leave_scope(repo.clone(), "someone-else"));
        state.live = true;
        state.resume_draft(&repo, "author");
        let draft = state.draft.as_ref().unwrap();
        assert_eq!((&*draft.notes, &*draft.tag, &*draft.target), ("unpublished notes", "v1", "main"));
        assert!(state.drafting && state.focused);
        state.draft = None;
        assert!(state.has_draft());
        state.resume_draft(&repo, "someone-else");
        assert_eq!(state.draft.take().unwrap().notes, "other notes");
        assert!(!state.has_draft());
        state.new_draft(Some("main".into()));
        assert!(!state.has_draft());
        state.draft.as_mut().unwrap().target = "release".into();
        assert!(state.has_draft());
    }

    #[test]
    fn closing_a_review_keeps_the_new_draft_and_drops_what_was_read() {
        let mut s = State::default();
        s.new_draft(Some("main".into()));
        assert_eq!(s.draft.as_ref().map(|d| d.target.as_str()), Some("main"));
        s.draft.as_mut().unwrap().tag = " v1.4.0 ".into();
        s.release.edit(s.draft.as_ref().unwrap().request());
        s.release.ask(&Context::default(), Command::Preview);
        assert!(matches!(&s.release.form, Some(GitHubRequest::Create { tag, .. }) if tag == "v1.4.0"));
        assert!(s.reviewing(View::Releases) && !s.reviewing(View::Actions));
        // A second New draft keeps what was typed.
        s.new_draft(Some("other".into()));
        assert_eq!(s.draft.as_ref().map(|d| d.target.as_str()), Some("main"));
        s.release.close_review();
        assert!(!s.reviewing(View::Releases));
        assert!(s.release.next.is_none() && s.release.preview.is_none());
        assert!(s.drafting && s.has_draft());
    }

    #[test]
    fn an_upload_runs_in_its_row_and_a_stop_before_sending_closes_quietly() {
        let ctx = Context::default();
        let mut actions = actions::State::default();
        let mut s = State::default();
        s.release.edit(GitHubRequest::Upload { release_id: 3, file: "a.zip".into() });
        s.release.reviewing = true;
        assert!(s.release.dialog());
        // Confirm asks; the write starts with the next poll. The row's file stays meanwhile.
        s.uploading = Some((3, "a.zip".into(), 6));
        s.release.next = Some(Command::Confirm);
        s.finish(&ctx, &mut actions);
        assert!(s.uploading.is_some());
        s.release.next = None;
        s.release.reviewing = false;
        s.release.write = Some(
            WriteTask::spawn(|cancel| loop {
                cancel.check()?;
                std::thread::sleep(Duration::from_millis(5));
            })
            .unwrap(),
        );
        s.finish(&ctx, &mut actions);
        assert!(s.uploading.is_some() && !s.release.dialog(), "the row shows it, not the dialog");
        s.release.write.as_ref().unwrap().cancel();
        s.release.stopping = true;
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.release.write.is_some() {
            assert!(Instant::now() < deadline);
            s.finish(&ctx, &mut actions);
        }
        assert!(s.uploading.is_none() && !s.release.dialog() && s.release.error.is_none());
    }

    #[test]
    fn file_choice_cannot_replace_a_file_under_review() {
        let mut state = State { live: true, ..State::default() };
        // Nothing waits for a file: a choice is ignored.
        state.pick_asset(Path::new("zero.zip"));
        assert!(state.release.form.is_none());
        // Add file on draft 3: the choice starts its review.
        state.upload_for = Some(3);
        assert_eq!(state.asset_path(), Some(Path::new("")));
        state.pick_asset(Path::new("dir/one.zip"));
        assert!(matches!(&state.release.form, Some(GitHubRequest::Upload { release_id: 3, file }) if file == Path::new("dir/one.zip")));
        assert!(state.release.reviewing);
        // A second choice while that review runs cannot replace the file; it is dropped.
        state.upload_for = Some(3);
        assert_eq!(state.asset_path(), None);
        state.pick_asset(Path::new("dir/two.zip"));
        assert!(matches!(&state.release.form, Some(GitHubRequest::Upload { file, .. }) if file == Path::new("dir/one.zip")));
        assert_eq!(state.upload_for, None);
        // Once the review closed, Add file again starts at the last file.
        state.release.close_review();
        state.upload_for = Some(3);
        assert_eq!(state.asset_path(), Some(Path::new("dir/one.zip")));
        state.pick_asset(Path::new("dir/three.zip"));
        assert!(matches!(&state.release.form, Some(GitHubRequest::Upload { file, .. }) if file == Path::new("dir/three.zip")));
        // A choice made after the connection is gone starts nothing.
        state.release = Panel::default();
        state.upload_for = Some(3);
        state.live = false;
        state.pick_asset(Path::new("dir/four.zip"));
        assert!(state.release.form.is_none() && !state.release.reviewing && state.upload_for.is_none());
    }

    #[test]
    fn a_new_draft_stays_selected_when_an_older_list_read_was_running() {
        let ctx = Context::default();
        let mut actions = actions::State::default();
        let mut s = State { live: true, ..State::default() };
        s.take_list(1, Listing { releases: vec![listed(2, false)], more: true, latest: Some(None) });
        // Load more is reading page 2 when Create draft finishes.
        s.list = Some((2, ReadTask::spawn(|cancel| loop {
            cancel.check()?;
            std::thread::sleep(Duration::from_millis(5));
        }).unwrap()));
        s.release.edit(GitHubRequest::Create { tag: "v9".into(), target: "main".into(), title: "Nine".into(), notes: String::new(), prerelease: false });
        s.release.write = Some(WriteTask::spawn(|_| Ok(GitHubResult::Created { release_id: 9 })).unwrap());
        let deadline = Instant::now() + Duration::from_secs(10);
        while s.release.write.is_some() {
            assert!(Instant::now() < deadline);
            s.finish(&ctx, &mut actions);
        }
        // The older read can't land and move the selection; the newest page is read again.
        assert!(s.list.is_none());
        assert_eq!((s.selected, s.want), (Some(9), Some(1)));
        // The line the app shows if the account changed while this was sent.
        assert!(s.release.success.as_deref().is_some_and(|line| line.ends_with("v9")), "{:?}", s.release.success);
    }

    #[test]
    fn generated_notes_apply_to_what_was_asked_and_replace_their_own_earlier_text() {
        let mut s = State::default();
        s.new_draft(Some("main".into()));
        let draft = s.draft.as_mut().unwrap();
        draft.tag = "v2".into();
        draft.notes = "Mine.".into();
        let ctx = Context::default();
        let mut actions = actions::State::default();
        let mut finish = |s: &mut State, tag: &str, notes: &str| {
            let generated = GitHubGeneratedNotes { title: "Two".into(), notes: notes.into() };
            s.generate = Some((tag.into(), "main".into(), ReadTask::spawn(move |_| Ok(generated)).unwrap()));
            let deadline = Instant::now() + Duration::from_secs(10);
            while s.generate.is_some() {
                assert!(Instant::now() < deadline);
                s.finish(&ctx, &mut actions);
            }
        };
        finish(&mut s, "v2", "GitHub one.");
        let draft = s.draft.as_ref().unwrap();
        assert_eq!((draft.title.as_str(), draft.notes.as_str()), ("Two", "Mine.\n\nGitHub one."), "hand-written notes stay first");
        // From empty notes, a second generate replaces the first, untouched, text.
        s.draft.as_mut().unwrap().notes.clear();
        finish(&mut s, "v2", "GitHub one.");
        finish(&mut s, "v2", "GitHub two.");
        assert_eq!(s.draft.as_ref().unwrap().notes, "GitHub two.");
        // Notes asked for another tag are dropped.
        finish(&mut s, "v1", "Old tag.");
        assert_eq!(s.draft.as_ref().unwrap().notes, "GitHub two.");
        let config = ForgeConfig::new(ForgeProvider::GitHub, "https://github.com").unwrap();
        let repo = ForgeRepository::new(config, "team/one").unwrap();
        assert!(s.leave_scope(repo.clone(), "author"));
        s.live = true;
        s.resume_draft(&repo, "author");
        finish(&mut s, "v2", "GitHub three.");
        assert_eq!(s.draft.as_ref().unwrap().notes, "GitHub three.");
        s.draft.as_mut().unwrap().notes.push_str(" Edited.");
        assert!(s.leave_scope(repo.clone(), "author"));
        s.live = true;
        s.resume_draft(&repo, "author");
        finish(&mut s, "v2", "GitHub four.");
        assert_eq!(s.draft.as_ref().unwrap().notes, "GitHub three. Edited.\n\nGitHub four.");
    }
}
