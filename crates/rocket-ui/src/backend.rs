//! The only bridge from widgets to Git. All calls run on backend tasks.
use crate::i18n::{tr, trf, trn};
use rocket_git::*;
mod refresh;
mod benchmark;
pub use refresh::{NetworkRefresh, Refresh, WorktreeRefresh};
pub(crate) use refresh::{NetworkRead, RefreshMode};
use std::{
    path::{Path, PathBuf},
    sync::{Arc, mpsc::SyncSender},
    time::Duration,
};

const HISTORY_PAGE_SIZE: usize = 200;

#[derive(Clone)]
pub struct Backend {
    client: GitClient,
    display_cache: Arc<crate::diff::cache::Cache>,
    pub executable: PathBuf,
    pub version: String,
    pub log: DiagnosticLog,
}
pub struct Snapshot {
    pub watcher: Option<Arc<RepositoryWatch>>,
    pub(crate) refresh_guard: Option<refresh::Guard>,
    pub(crate) restored_history: Option<crate::worktree_view::History>,
    pub info: RepositoryInfo,
    /// Reuse discovery for diff reads; mutable Git data is still read per request.
    pub repository: Repository,
    pub head: Option<Head>,
    /// Shared by the change list, editor and drag handling while the tab is mutable.
    pub status: Option<Arc<Status>>,
    pub branches: Vec<Branch>,
    pub remotes: Vec<Remote>,
    pub stashes: Vec<StashEntry>,
    pub state: Option<OperationState>,
    /// Rocket's reviewed cherry-pick/revert sequence, read only while Git's
    /// sequencer is active.
    pub sequence: Option<CommitSequence>,
    pub history: Option<HistoryPage>,
    pub warnings: Vec<String>,
    /// How long Git took to order the first History page in this refresh. `history`
    /// may be an earlier refresh's page, kept for the pages loaded after it.
    pub ordering: Option<Duration>,
    /// Ordering was slow and the repository has no commit index that would speed it up.
    pub history_notice: bool,
    /// How many loads in a row were slow like that, this one included. The app carries
    /// the count from one refresh to the next and counts Load more pages too.
    pub slow_loads: u8,
}
#[derive(Clone, Debug)]
pub enum Action {
    Stage(Vec<RepoPath>),
    StageAll,
    Unstage(Vec<RepoPath>),
    UnstageAll,
    ApplyReview(Arc<ChangeReview>, Vec<usize>),
    MarkResolved(RepoPath),
    SaveConflict {
        preview: Arc<ConflictPreview>,
        text: String,
        stage: bool,
    },
    KeepConflictSide {
        preview: Arc<WholeConflictPreview>,
        keep: ConflictKeep,
    },
    Commit(String),
    UndoCommit(Arc<UndoCommitPreview>),
    Rebase(Arc<RebasePreview>),
    MailImport(Arc<MailImportPreview>),
    Bisect(Arc<BisectPreview>),
    HistoryIndex(HistoryIndexChange),
    BisectAuto { preview: Arc<BisectAutoPreview>, progress: Arc<std::sync::Mutex<BisectAutoProgress>>, storage: PathBuf },
    Recovery(Arc<RecoveryPreview>),
    Tag(Arc<TagPreview>),
    RemoteTag(Arc<RemoteTagPreview>),
    /// Delete the reviewed local tags in order (only the ready ones).
    TagBatch(Arc<TagBatchReview<TagPreview>>),
    /// Publish the reviewed local tags in order (only the ready ones).
    RemoteTagBatch(Arc<TagBatchReview<RemoteTagPreview>>),
    Worktree(Arc<WorktreePreview>),
    Submodule(Arc<SubmodulePreview>),
    SubmoduleAction(Arc<SubmoduleActionPreview>),
    Lfs(Arc<LfsPreview>),
    LfsLock(Arc<LfsLockPreview>),
    FileEdit(Arc<FileEditPreview>),
    ApplyPatch(Arc<PatchPreview>),
    ExportPatch(Arc<PatchExportPreview>),
    ExportPatchSeries(Arc<PatchSeriesPreview>),
    CommitAction {
        preview: Arc<CommitPreview>,
        message: Option<String>,
    },
    SetSigning {
        expected: Arc<RepositorySigning>,
        options: SigningOptions,
    },
    SetIssueLinks {
        expected: IssueLinkSettings,
        rules: Vec<IssueLinkRule>,
    },
    SetIdentity {
        expected: RepositoryIdentity,
        identity: LocalIdentity,
    },
    CreateBranch(String),
    SwitchBranch(Vec<u8>),
    /// A new local branch `name` tracking the remote-tracking ref `upstream`, switched to.
    CheckOutRemote { name: Vec<u8>, upstream: Vec<u8> },
    /// After a branch switch; the path limits sources to the MCP fixture folder.
    UpdateSubmodules(Option<PathBuf>),
    RenameBranch(Vec<u8>, String),
    DeleteBranch(Vec<u8>),
    DeleteBranches(Vec<Vec<u8>>),
    /// A confirmed custom command: exactly this program and these arguments.
    RunCommand {
        name: String,
        program: PathBuf,
        arguments: Vec<std::ffi::OsString>,
        storage: PathBuf,
    },
    AddRemote {
        name: Vec<u8>,
        url: Vec<u8>,
    },
    EditRemote {
        expected: Remote,
        kind: RemoteUrlKind,
        url: Option<Vec<u8>>,
    },
    RemoveRemote(Remote),
    Fetch(Vec<u8>),
    FetchWithTags(Vec<u8>, FetchTags),
    Pull,
    PullFetch,
    PullReviewed(Arc<PullPreview>),
    ForcePush(Arc<ForcePushPreview>),
    AtomicPush(Arc<AtomicPushPreview>),
    Ignore(Arc<IgnorePreview>),
    Workflow { review: Arc<crate::workflows::Review>, selected:Vec<Vec<u8>> },
    Push {
        remote: Vec<u8>,
        local: Vec<u8>,
        destination: Vec<u8>,
        set_upstream: bool,
    },
    Stash {
        message: String,
        include_untracked: bool,
        /// Empty saves every change; otherwise only these changed files.
        paths: Vec<RepoPath>,
    },
    ApplyStash {
        entry: StashEntry,
        restore_index: bool,
    },
    DropStash(StashEntry),
    Merge {
        target: String,
        mode: MergeMode,
    },
    MergeReviewed(Arc<MergePreview>),
    GitFlowInit(Arc<GitFlowInitPreview>),
    GitFlowStart(Arc<GitFlowStartPreview>),
    GitFlowFinish(Arc<GitFlowFinishPreview>),
    ContinueMerge(String),
    AbortMerge,
    FinishMerge,
}
impl Action {
    pub fn label(&self) -> &'static str {
        match self {
            Self::Stage(_) | Self::StageAll => "stage",
            Self::Unstage(_) | Self::UnstageAll => "unstage",
            Self::ApplyReview(review, _) => {
                if review.staged() {
                    "unstage-selection"
                } else {
                    "stage-selection"
                }
            }
            Self::MarkResolved(_) => "mark-resolved",
            Self::SaveConflict { .. } => "conflict-save",
            Self::KeepConflictSide { .. } => "conflict-keep",
            Self::Commit(_) => "commit",
            Self::UndoCommit(_) => "undo-commit",
            Self::CommitAction { preview, .. } => preview.request().label(),
            Self::Rebase(preview) => preview.action().label(),
            Self::MailImport(preview) => preview.action().label(),
            Self::Bisect(preview) => preview.action().label(),
            Self::HistoryIndex(change) => change.label(),
            Self::BisectAuto { .. } => "bisect-auto",
            Self::Recovery(preview) => preview.action().label(),
            Self::Tag(preview) => preview.action().label(),
            Self::RemoteTag(preview) => preview.action().label(),
            Self::TagBatch(_) => "tag-delete-batch",
            Self::RemoteTagBatch(_) => "remote-tag-publish-batch",
            Self::Worktree(preview) => preview.label(),
            Self::Submodule(preview) => preview.label(),
            Self::SubmoduleAction(preview) => preview.label(),
            Self::Lfs(preview) => preview.action().label(),
            Self::LfsLock(preview) => preview.action().label(),
            Self::FileEdit(preview) => preview.source().label(),
            Self::ApplyPatch(preview) => preview.label(),
            Self::ExportPatch(_) => "patch-export",
            Self::ExportPatchSeries(_) => "patch-series-export",
            Self::SetSigning { .. } => "signing-save",
            Self::SetIdentity { .. } => "identity-save",
            Self::SetIssueLinks { .. } => "issue-links-save",
            Self::CreateBranch(_) => "branch-create",
            Self::SwitchBranch(_) => "branch-switch",
            Self::CheckOutRemote { .. } => "branch-checkout-remote",
            Self::UpdateSubmodules(_) => "submodule-checkout",
            Self::RenameBranch(..) => "branch-rename",
            Self::DeleteBranch(_) => "branch-delete",
            Self::DeleteBranches(_) => "branch-delete-batch",
            Self::RunCommand { .. } => "custom-command",
            Self::AddRemote { .. } => "remote-add",
            Self::EditRemote { .. } => "remote-edit",
            Self::RemoveRemote(_) => "remote-remove",
            Self::Fetch(_) | Self::FetchWithTags(..) => "fetch",
            Self::Pull => "pull",
            Self::PullFetch => "pull-fetch",
            Self::PullReviewed(_) => "pull-apply",
            Self::Push { .. } => "push",
            Self::ForcePush(_) => "force-push",
            Self::AtomicPush(_) => "atomic-push",
            Self::Ignore(_) => "ignore-save",
            Self::Workflow{review,..} => review.label(),
            Self::Stash { .. } => "stash-push",
            Self::ApplyStash { .. } => "stash-apply",
            Self::DropStash(_) => "stash-drop",
            Self::Merge { .. } | Self::MergeReviewed(_) => "merge",
            Self::ContinueMerge(_) => "merge-continue",
            Self::AbortMerge => "merge-abort",
            Self::FinishMerge => "merge-finish",
            Self::GitFlowInit(_) => "gitflow-init",
            Self::GitFlowStart(_) => "gitflow-start",
            Self::GitFlowFinish(_) => "gitflow-finish",
        }
    }
}
/// Command outcome is independent from every later refresh/verification outcome.
#[derive(Default, Debug)]
pub struct Outcome {
    #[doc(hidden)]
    pub network_refresh: Option<NetworkRefresh>,
    pub undo_commit: Option<Arc<UndoCommit>>,
    pub command_succeeded: bool,
    /// A rebase or import stopped to wait for you, which isn't a failure.
    pub paused: bool,
    /// Clear only the submitted draft when a composed push fails after commit.
    pub local_commit_created: bool,
    /// Machine-readable recovery observations for composed workflows. Keep raw
    /// command output, credentials and configuration out of this contract.
    pub workflow: Option<WorkflowOutcome>,
    pub recovery_pending: bool,
    pub summary: String,
    pub details: Vec<String>,
    pub raw_output: String,
    pub open_repository: Option<PathBuf>,
    pub retained_workspace: Option<PathBuf>,
    pub conflict: Option<ConflictOutcome>,
    pub whole_conflict: Option<WholeConflictOutcome>,
    pub lfs_locks: Option<LfsLocks>,
    pub pull_fetched: Option<Arc<PullFetched>>,
    /// Nothing happened worth a line: no notice, Activity entry or refresh.
    pub quiet: bool,
}
#[derive(Debug)]
pub enum WorkflowOutcome {
    CommitPush {
        phase: &'static str,
        commit: Option<ObjectId>,
        reviewed_commit_confirmed: bool,
        remote_outcome: &'static str,
        cancelled: bool,
    },
    Saved {
        phase: &'static str,
        stash: Option<ObjectId>,
        journal: PathBuf,
        cancelled: bool,
    },
}
#[derive(Debug)]
pub struct ConflictOutcome {
    pub saved: bool,
    pub staged: bool,
    pub preview: Option<Arc<ConflictPreview>>,
}
#[derive(Debug)]
pub struct WholeConflictOutcome {
    pub keep: ConflictKeep,
    pub file_change: Option<WholeFileChange>,
    pub staged: bool,
}
impl Outcome {
    fn lfs_lock(&mut self, report: LfsLockReport) {
        let command = self.observe(tr("Send lock operation"), report.result).is_some();
        let local = self
            .observe(tr("Verify local file and staging"), report.local)
            .is_some();
        let observed = self.observe(tr("Refresh server locks"), report.observed);
        let matches = self
            .observe(tr("Confirm server result"), report.verified)
            .is_some();
        self.lfs_locks = observed;
        self.command_succeeded = command && local && matches;
        self.recovery_pending = !self.command_succeeded;
        self.summary=match report.outcome {
            LfsLockOutcome::NotStarted=>tr("LFS lock write was not started. Refresh and review the reported error."),
            LfsLockOutcome::ConfirmedByHelper if self.command_succeeded=>tr("LFS lock operation completed; server state and local contents verified."),
            LfsLockOutcome::ConfirmedByHelper=>tr("The helper confirmed the lock operation, but verification needs review. Refresh locks before retrying."),
            LfsLockOutcome::Unknown=>tr("LFS lock request was interrupted or failed. Remote outcome is uncertain; refresh locks before retrying."),
        }.into();
        self.details.push(trf!("Remote outcome: {outcome}. No automatic retry or rollback. Staging and commits are not changed by locking.", outcome = report.outcome.code()));
        if command && !matches {
            self.details.push(tr("The refreshed lock list did not confirm the requested result, or could not be read.").into());
        }
    }
    fn patch(&mut self, report: PatchReport, updates_modes: bool) {
        let command = self
            .observe(tr("Apply reviewed patch"), report.result)
            .is_some();
        let verified = self
            .observe(tr("Verify patch files"), report.verification)
            .is_some();
        self.command_succeeded = command && verified;
        self.recovery_pending = !verified || (!command && !report.changed.is_empty());
        self.summary = if command && verified {
            let staging = if updates_modes {
                tr("reviewed executable modes recorded in the index")
            } else {
                tr("staging unchanged")
            };
            trf!("Updated and verified {count} file(s); {staging}.", count = report.changed.len(), staging)
        } else {
            trf!(
                "Patch stopped after changing {count} file(s). Review the result before retrying; recovery copies are retained.",
                count = report.changed.len()
            )
        };
        for path in report.changed {
            self.details
                .push(trf!("Changed: {path}", path = path.display_lossy()));
        }
        for path in report.recovery {
            self.details
                .push(trf!("Recovery copies: {path}", path = path.display()));
        }
        if updates_modes {
            self.details.push(tr("Mode publication preserves existing staged blobs; new executable files are staged. The original index is retained with the recovery copies.").into());
        }
        self.details.push(tr("Use Repository → History & Recovery → File Backups & Restore to recover completed copies. Interrupted preparations remain on disk for inspection.").into());
        self.observe(tr("Refresh changes"), report.status);
    }
    fn file_edit(&mut self, report: FileEditReport) {
        let command = self
            .observe(tr("Apply file operation"), report.result)
            .is_some();
        let verified = self
            .observe(tr("Verify working file"), report.verification)
            .is_some();
        self.command_succeeded = command && report.applied;
        self.recovery_pending = !verified || (report.applied && !command);
        self.summary = if command && report.applied && verified {
            tr("Working file updated and verified; staging unchanged.")
        } else if report.applied {
            tr("File operation changed the path but needs review; recovery copies retained.")
        } else {
            tr("File operation did not complete. Inspect the current file before retrying.")
        }
        .into();
        if let Some(directory) = report.recovery_directory {
            self.details.push(trf!("Recovery copies: {path}. Open Repository → History & Recovery → File Backups & Restore to recover a completed copy. Incomplete preparations remain on disk for inspection.", path = directory.display()));
        }
        self.observe(tr("Refresh changes"), report.status);
    }
    fn worktree(&mut self, report: WorktreeWriteReport) {
        self.command(report.command);
        self.details
            .push(trf!("Reviewed folder: {path}", path = report.destination.display()));
        if let Some(f) = report.failure {
            self.details
                .insert(0, format!("[{}] {}", f.code(), f.guidance()));
        }
        if let Some(entries) = self.observe(tr("Observe worktrees"), report.observed) {
            let present = entries.iter().any(|e| e.path == report.destination);
            self.details.push(trf!(
                "Reviewed folder registration: {registration}. Folder currently {state}.",
                registration = if present { tr("present") } else { tr("absent") },
                state = if report.destination.exists() { tr("exists") } else { tr("absent") }
            ));
        }
        let verified = self
            .observe(tr("Verify worktree result"), report.verification)
            .is_some();
        if let Some(path) = report.retained_workspace {
            self.details.push(trf!("Retained preparation folder: {path}. Inspect it and the worktree registration with Git; its checkout may already have moved to the reviewed folder. No recursive cleanup or retry was attempted.", path = path.display()));
            self.retained_workspace = Some(path);
        }
        if let Some(reference) = report.recovery_reference {
            self.details.push(trf!("Committed tip retained at {reference}. This is not a backup of uncommitted files. The original branch is not deleted.", reference));
        }
        if let Some(path) = report.retained_metadata {
            self.details.push(trf!("The working folder is gone, but Git metadata remains at {path}. Inspect it with Git before retrying; Rocket did not delete this metadata itself.", path = path.display()));
        }
        if let Some(path) = report.metadata_backup {
            self.details.push(trf!("Retained Git metadata: {path}. Inspect this recovery data and the current registration before retrying. It is not a backup of working files, and is never restored automatically.", path = path.display()));
        }
        if self.command_succeeded && verified {
            self.summary = tr("Worktree operation completed and verified.").into();
        } else {
            self.recovery_pending = true;
            self.summary =
                tr("Worktree operation needs review. Inspect the observed folder before retrying.")
                    .into();
            if verified {
                self.details.push(tr("The observed worktree already matches the reviewed result, although completion was interrupted. Do not repeat it blindly.").into());
            }
        }
    }
    fn lfs(&mut self, report: LfsWriteReport, action: &LfsAction) {
        let completed = self.observe(tr("Apply LFS operation"), report.result).is_some();
        let verified = self
            .observe(tr("Verify LFS result"), report.verification)
            .is_some();
        self.observe(tr("Refresh LFS"), report.observed);
        self.command_succeeded = completed && verified;
        self.recovery_pending = !completed || !verified;
        self.summary = if completed && verified { tr("LFS operation completed and verified; staging unchanged.") } else { tr("LFS operation needs review. Inspect the refreshed state before retrying; cancellation is not rollback.") }.into();
        if let Some(upload) = report.upload_outcome {
            self.summary = match upload {
                LfsUploadOutcome::NotStarted => tr("LFS upload was not started. Review the reported error before retrying."),
                LfsUploadOutcome::ConfirmedByHelper if verified => tr("The LFS helper confirmed the reviewed objects are available remotely; repository state is unchanged."),
                LfsUploadOutcome::ConfirmedByHelper => tr("The LFS helper confirmed the upload, but local verification needs review."),
                LfsUploadOutcome::Unknown => tr("LFS upload was interrupted or failed. Remote availability is uncertain; some objects may already have arrived."),
            }.into();
            self.details.push(trf!("Upload outcome: {outcome}. Git branches were not published. Publish the branch separately; an upload covers only the reviewed commit's file tree, not older history.", outcome = upload.code()));
            return;
        }
        let phase = if matches!(action, LfsAction::Track { .. } | LfsAction::Untrack { .. }) {
            match report.completed_steps {
                0 => {
                    tr("Attributes were not moved or published. Any prepared recovery data is retained.")
                }
                1 => {
                    tr("Original attributes retained in recovery; replacement was not published. Inspect .gitattributes before retrying.")
                }
                _ => {
                    tr("Root .gitattributes saved. Stage it and intended file conversions separately; existing pointers and history were not converted.")
                }
            }
        } else if matches!(action, LfsAction::Checkout(_)) {
            match report.completed_steps {
                0 => tr("Working file was not moved; no prepared content was published."),
                1 => tr("Original pointer retained; prepared contents have not been published."),
                _ => tr("Contents published; the original pointer is retained for recovery."),
            }
        } else if report.completed_steps > 0 {
            tr("Download finished. Review verification and refresh results below.")
        } else {
            tr("Download did not complete; any partial cache data is retained.")
        };
        self.details.push(phase.into());
        if let Some(path) = report.recovery_directory {
            self.details.push(trf!(
                "Recovery data: {path}. Read RECOVERY.md before restoring anything.",
                path = path.display()
            ));
            self.retained_workspace = Some(path);
        }
    }
    fn submodule(&mut self, report: SubmoduleWriteReport) {
        let completed = self
            .observe(tr("Run submodule checkout"), report.result)
            .is_some();
        let verified = self
            .observe(tr("Verify submodule checkout"), report.verification)
            .is_some();
        self.observe(tr("Refresh submodules"), report.observed);
        self.command_succeeded = completed && verified;
        self.recovery_pending = !self.command_succeeded;
        self.summary = if self.command_succeeded { tr("Submodule checkout completed and verified; parent staging unchanged.") } else { tr("Submodule operation needs review. Inspect the refreshed checkout before retrying; cancellation is not rollback.") }.into();
        if let Some(reference) = report.recovery_reference {
            self.details.push(trf!(
                "Previous submodule commit retained at {reference} inside the submodule.", reference
            ));
        }
        if let Some(path) = report.retained_directory {
            self.details.push(trf!("Preparation data retained at {path}. Existing files were not replaced; no automatic cleanup was performed.", path = path.display()));
        }
    }
    fn submodule_action(&mut self, report: SubmoduleActionReport) {
        let completed = self
            .observe(tr("Apply submodule action"), report.result)
            .is_some();
        // A stopped command is not expected to match the intended final state.
        // Keep its actual error prominent instead of adding a redundant mismatch.
        let verified = completed
            && self
                .observe(tr("Verify submodule action"), report.verification)
                .is_some();
        self.observe(tr("Refresh submodules"), report.observed);
        self.command_succeeded = completed && verified;
        self.recovery_pending = !self.command_succeeded;
        self.summary = if self.command_succeeded {
            tr("Submodule action completed and verified.")
        } else if report.completed_steps.is_empty() {
            tr("Submodule action stopped before publication was confirmed. Check the error and retained preparation before retrying.")
        } else {
            tr("Submodule action needs review after completed steps. Inspect the refreshed state and recovery data; cancellation is not rollback.")
        }.into();
        if !report.completed_steps.is_empty() {
            self.details
                .push(trf!("Completed: {steps}.", steps = report.completed_steps.join(", ")));
        }
        if let Some(path) = report.recovery_directory {
            self.details.push(trf!("Recovery data: {path}. Read RECOVERY.md (and MOVE-RECOVERY.md for moves) and compare newer edits before restoring anything. Removal retains the checkout here; no automatic cleanup runs.", path = path.display()));
        }
    }
    pub(crate) fn tag(&mut self, report: TagWriteReport) {
        self.command(report.result);
        if let Some(observed) = self.observe(tr("Observe local tag"), report.observed) {
            self.details.push(match observed {
                Some(tag) => trf!(
                    "Observed local tag object: {id} ({kind})",
                    id = tag.id, kind = tag.object_type
                ),
                None => tr("Observed local tag: absent.").into(),
            });
        }
        let verified = self
            .observe(tr("Verify tag result"), report.verification)
            .is_some();
        if let Some(reference) = report.recovery_reference {
            self.details.push(trf!("Exact deleted object retained at {reference}. Recover it with Git update-ref using this object; creating a new annotated tag would not preserve the original annotation/signature.", reference));
        }
        if let Some(failure) = report.failure {
            self.details
                .push(format!("[{}] {}", failure.code(), failure.guidance()));
        }
        if self.command_succeeded && verified {
            self.summary =
                tr("Local tag operation completed and verified; remote tags unchanged.").into();
        } else {
            self.summary =
                tr("Tag operation needs review. Inspect the observed result before retrying.").into();
            self.recovery_pending = true;
            if verified {
                self.details.push(tr("The tag already matches the reviewed result, although Git did not confirm completion. Do not repeat the operation blindly.").into());
            }
        }
    }
    fn atomic_push(&mut self, report: AtomicPushReport, p: &AtomicPushPreview) {
        self.command(report.result);
        let observed = self.observe(tr("Observe remote branches"), report.observed);
        let verified = self
            .observe(tr("Verify atomic result"), report.verification)
            .is_some();
        self.command_succeeded &= verified && !report.error_diagnostics;
        self.summary=if self.command_succeeded{tr("Atomic push completed and all selected tips verified.")}else{match report.remote_state{AtomicPushRemoteState::Published=>tr("Every remote tip matches the review, but Git did not confirm completion. Do not retry blindly."),AtomicPushRemoteState::Unchanged=>tr("Selected remote branches are unchanged; this transaction was not published."),AtomicPushRemoteState::Different=>tr("The remote differs from the reviewed or requested state. Inspect every branch before retrying."),AtomicPushRemoteState::Unknown=>tr("Remote outcome is unknown. Inspect the destination before retrying.")}}.into();
        if let Some(ids) = observed {
            for (e, id) in p.entries().iter().zip(ids) {
                self.details.push(format!(
                    "{}: {}",
                    String::from_utf8_lossy(&e.selection.remote_branch),
                    id.map_or(tr("absent").into(), |id| id.to_string())
                ));
            }
        }
        if report.error_diagnostics {
            self.details
                .push(tr("Git reported additional errors; inspect the local output.").into())
        }
    }
    fn ignore(&mut self, report: IgnoreReport) {
        self.command(report.result.map(|()| WriteOutput {
            stdout: vec![],
            stderr: vec![],
        }));
        self.observe(tr("Refresh ignored files"), report.status);
        if let Some(path) = report.recovery {
            self.details
                .push(trf!("Recovery copies: {path}", path = path.display()));
        }
        self.summary=if self.command_succeeded{tr(".gitignore saved and verified. Nothing was staged or untracked.")}else if report.published{tr("The file was published, but verification needs review. Inspect current rules and recovery copies.")}else if report.restored{tr("Save interrupted. The original rules were restored.")}else{tr("Save did not complete. Inspect current rules and any recovery copies before retrying.")}.into();
    }

    fn force_push(&mut self, report: ForcePushReport, preview: &ForcePushPreview) {
        self.command(report.result);
        let observed = self.observe(tr("Observe remote branch"), report.observed);
        let verified = self
            .observe(tr("Verify remote branch"), report.verification)
            .is_some();
        self.command_succeeded &= verified && !report.error_diagnostics;
        self.summary = match &observed {
            Some(Some(id)) if id == preview.source() && self.command_succeeded => tr("Force-with-lease push completed and verified."),
            Some(Some(id)) if id == preview.source() => tr("The remote already matches the reviewed replacement, but completion needs inspection. Do not repeat this push blindly."),
            Some(Some(id)) if id == preview.expected() => tr("The remote still matches the reviewed original tip. This update is not confirmed."),
            Some(Some(_)) => tr("The remote branch has a different tip. Inspect the latest history and prepare a new review."),
            Some(None) => tr("The remote branch is now absent. Inspect the remote before taking another action."),
            None => tr("Remote state is unknown. Inspect the destination before retrying; an interrupted push may already have changed it."),
        }.into();
        if let Some(Some(id)) = observed {
            self.details.push(trf!("Observed remote tip: {id}.", id));
        }
        if report.error_diagnostics {
            self.details
                .push(tr("Git also reported an error; inspect the optional local Git output.").into());
        }
    }
    pub(crate) fn remote_tag(&mut self, report: RemoteTagWriteReport) {
        self.command(report.result);
        match self.observe(tr("Observe remote tag"), report.observed) {
            Some(Some(id)) => self
                .details
                .push(trf!("Observed remote tag object: {id}.", id)),
            Some(None) => self.details.push(tr("Observed remote tag: absent.").into()),
            None => self
                .details
                .push(tr("Remote state is unknown. Refresh before deciding whether to retry.").into()),
        }
        let verified = self
            .observe(tr("Verify remote tag"), report.verification)
            .is_some();
        self.command_succeeded &= verified && !report.error_diagnostics;
        self.recovery_pending = !self.command_succeeded;
        self.summary = if self.command_succeeded {
            tr("Remote tag change completed and verified.")
        } else if verified {
            tr("The remote already matches the reviewed result, but completion needs inspection. Do not repeat the operation blindly.")
        } else {
            tr("Remote tag change was not confirmed. Inspect the observed state and errors before retrying.")
        }.into();
        if report.error_diagnostics {
            self.details
                .push(tr("Git also reported an error; inspect the optional local Git output.").into());
        }
    }
    fn conflict(&mut self, report: ConflictSaveReport, stage_requested: bool) {
        self.command_succeeded = self.observe(tr("Save resolution"), report.result).is_some();
        self.summary = if report.staged {
            tr("Resolution saved and staged; no commit created")
        } else if report.saved && self.command_succeeded {
            tr("File saved; conflict remains unstaged")
        } else if report.saved && stage_requested {
            tr("File saved; staging not confirmed. Review refreshed Changes before retrying")
        } else if report.saved {
            tr("File replacement completed but verification failed; inspect the working file and recovery copies")
        } else {
            tr("Conflict save not completed; draft retained")
        }
        .into();
        self.conflict = Some(ConflictOutcome {
            saved: report.saved,
            staged: report.staged,
            preview: report.preview.map(Arc::new),
        });
        if let Some(directory) = report.recovery_directory {
            self.details.push(trf!("Recovery copies retained at {path}. If publication failed, inspect the working file and these copies before retrying; a failed replacement may have moved the original.", path = directory.display()));
        }
        self.observe(tr("Refresh changes"), report.status);
        self.observe(tr("Refresh operation"), report.state);
    }
    fn whole_conflict(&mut self, report: WholeConflictReport, keep: ConflictKeep) {
        self.command_succeeded = self.observe(tr("Keep version"), report.result).is_some();
        let side = match keep {
            ConflictKeep::Ours => tr("ours"),
            ConflictKeep::Theirs => tr("theirs"),
            ConflictKeep::Deletion => tr("the deletion"),
        };
        self.summary = match (report.staged, report.file_change) {
            (true, Some(WholeFileChange::Replaced)) => {
                trf!("Kept {side}: working file replaced and staged; no commit created", side)
            }
            (true, Some(WholeFileChange::Created)) => {
                trf!("Kept {side}: working file created and staged; no commit created", side)
            }
            (true, Some(WholeFileChange::Removed)) => tr("Kept the deletion: working file moved to recovery and the deletion staged; no commit created").into(),
            (true, None) if keep == ConflictKeep::Deletion => {
                tr("Kept the deletion: staged; no working path was removed").into()
            }
            (true, None) => {
                trf!("Kept {side}: reviewed index entry staged; working contents left unchanged", side)
            }
            (false, Some(_)) => tr("Working file changed; staging not confirmed. Review refreshed Changes before retrying").into(),
            (false, None) => tr("Whole-file resolution not completed; nothing was staged").into(),
        };
        self.whole_conflict = Some(WholeConflictOutcome {
            keep,
            file_change: report.file_change,
            staged: report.staged,
        });
        if let Some(directory) = report.recovery_directory {
            self.details.push(trf!("Recovery copies retained at {path}. Check the resolution, then remove only copies you no longer need. If publication failed, inspect the working file and these copies before retrying.", path = directory.display()));
        }
        self.observe(tr("Refresh changes"), report.status);
        self.observe(tr("Refresh operation"), report.state);
    }
    pub(crate) fn observe<T>(&mut self, phase: &str, result: Result<T>) -> Option<T> {
        match result {
            Ok(value) => Some(value),
            Err(error) => {
                if let Error::SecretProtection(failure) = &error {
                    self.summary = secret_protection_summary(failure);
                }
                self.details
                    .push(format!("{phase}: {}", user_error(&error)));
                self.keep_raw(&error);
                None
            }
        }
    }
    fn keep_raw(&mut self, error: &Error) {
        if let Error::Git { stdout, stderr, .. } = error {
            self.raw_output.push_str(&String::from_utf8_lossy(stdout));
            self.raw_output.push_str(&String::from_utf8_lossy(stderr));
        }
    }
    fn command(&mut self, result: Result<WriteOutput>) {
        if let Some(output) = self.observe(tr("Command"), result) {
            self.command_succeeded = true;
            self.keep_output(output);
        }
    }
    fn keep_output(&mut self, output: WriteOutput) {
        self.raw_output
            .push_str(&String::from_utf8_lossy(&output.stdout));
        self.raw_output
            .push_str(&String::from_utf8_lossy(&output.stderr));
    }
    fn write(&mut self, report: WriteReport) {
        self.command(report.result);
        self.observe(tr("Refresh changes"), report.status);
    }
    pub(crate) fn branch(&mut self, report: BranchWriteReport) {
        self.write(report.write);
        self.observe(tr("Refresh branches"), report.branches);
    }
    fn stash(&mut self, report: StashWriteReport) {
        if report.write.operation == WriteOperation::ApplyStash
            && report
                .write
                .status
                .as_ref()
                .is_ok_and(|s| s.entries.iter().any(|e| e.kind == EntryKind::Unmerged))
        {
            self.recovery_pending = true;
            self.summary = tr("Stash apply left conflicts; saved stash retained").into();
            self.details.push(tr("Review Changes, resolve conflicts, and stage the resolved files. There is no stash abort operation. The saved stash remains available; do not apply it again over unresolved changes.").into());
        } else if report.write.result.is_err() {
            self.details.push(tr("Inspect the refreshed changes and stash list before retrying. Applying a stash never removes its saved entry.").into());
        }
        self.write(report.write);
        self.observe(tr("Refresh stashes"), report.stashes);
    }
    fn remote(&mut self, report: RemoteWriteReport) {
        self.command(report.result);
        self.observe(tr("Refresh remotes"), report.remotes);
        self.observe(tr("Refresh branches"), report.branches);
        if let Some(status) = report.status {
            self.observe(tr("Refresh changes"), status);
        }
    }
    pub(crate) fn merge(&mut self, report: MergeWriteReport) {
        let unfinished = report.state.as_ref().is_ok_and(|s| !s.is_idle());
        let unreadable =
            report.state.is_err() || report.write.status.is_err() || report.branches.is_err();
        self.recovery_pending = unfinished || unreadable;
        if let Some(failure) = report.failure {
            self.details
                .push(format!("[{}] {}", failure.code(), failure.guidance()));
        }
        if report.failure == Some(MergeFailure::AlreadyCommitted) {
            self.summary = tr("Merge commit exists; clear the leftover merge state in Changes. HEAD and local files will be kept.").into();
        } else if report.failure == Some(MergeFailure::Conflicts) {
            self.summary =
                tr("Merge paused with conflicts; resolve in Changes, then Continue or Abort.").into();
        } else if unfinished {
            self.summary =
                tr("Merge is unfinished. Review Changes and Continue or Abort; do not start it again.")
                    .into();
        } else if unreadable {
            self.summary = tr("Merge outcome needs review because repository refresh was incomplete. Refresh before another operation.").into();
        } else if report.write.result.is_err() {
            self.details.push(tr("The attempted operation may have changed files or HEAD. Inspect the refreshed state before retrying; cancellation is not rollback.").into());
        }
        self.write(report.write);
        self.observe(tr("Refresh operation"), report.state);
        self.observe(tr("Refresh branches"), report.branches);
    }
    /// What `--update-refs` did to the other branches, from the refreshed branch list.
    fn update_refs(&mut self, preview: &RebasePreview, report: &RebaseWriteReport) {
        if !preview.update_refs() {
            return;
        }
        let finished = report.state.as_ref().is_ok_and(|s| !s.rebase);
        let Ok(branches) = &report.branches else {
            return;
        };
        for dependent in preview.dependents() {
            let name = crate::style::short_ref(&dependent.reference);
            let now = branches
                .iter()
                .find(|b| b.reference == dependent.reference)
                .map(|b| &b.target);
            self.details.push(match (&dependent.checked_out_at, now) {
                (Some(path), _) => trf!(
                    "{name} stays at {id}: it is checked out in {path}.",
                    name, id = &dependent.target.as_str()[..9],
                    path = crate::views::display_path(path)
                ),
                (None, _) if !finished => {
                    trf!("{name} moves when the rebase finishes (--update-refs).", name)
                }
                (None, Some(now)) if *now != dependent.target => trf!(
                    "{name} moved with the rebase: {from} → {to}.",
                    name, from = &dependent.target.as_str()[..9],
                    to = &now.as_str()[..9]
                ),
                (None, Some(_)) => {
                    trf!("{name} did not move; it still points at its old commit.", name)
                }
                (None, None) => trf!("{name} no longer exists.", name),
            });
        }
    }
    fn rebase(&mut self, report: RebaseWriteReport) {
        self.recovery_pending = report.state.as_ref().is_ok_and(|s| s.rebase);
        let paused = paused_summary(tr("commit"), &report);
        let branch_moved = report.failure == Some(RebaseFailure::RecoveryBranchMoved);
        // Git waiting for you, as opposed to a step that failed where it stood.
        let waiting = report.stop.is_some()
            || matches!(
                report.failure,
                Some(RebaseFailure::ConflictsRemain | RebaseFailure::Paused | RebaseFailure::EmptyChange | RebaseFailure::CommandStopped)
            );
        if let Some(failure) = report.failure {
            self.details
                .push(format!("[{}] {}", failure.code(), failure.guidance()));
        }
        self.details.push(trf!(
            "Original branch tip retained at {reference}. This is a local operation; nothing was pushed.",
            reference = report.recovery_reference
        ));
        self.write(report.write);
        self.observe(tr("Refresh operation"), report.state);
        self.observe(tr("Refresh branches"), report.branches);
        self.observe(tr("Clean saved rebase plan"), report.journal_cleanup);
        if branch_moved {
            self.summary =
                tr("Rebase branch changed; inspect history and finish recovery with Git.").into();
        } else if let Some(stop) = &report.stop {
            self.summary = match stop {
                RebaseStop::Edit(commit) => trf!(
                    "Stopped to edit {id}: stage changes and Continue to amend them into it, or Continue unchanged.",
                    id = &commit.as_str()[..9]
                ),
                RebaseStop::Break => {
                    tr("Stopped at a planned break. Inspect the result, then Continue the plan.").into()
                }
                RebaseStop::Command(_) => {
                    tr("Stopped after a planned command that failed or left changes. Review Changes, then Continue, Skip or Abort.").into()
                }
            };
        } else if self.recovery_pending && waiting {
            self.summary = paused;
        } else if self.recovery_pending {
            self.summary = tr("Rebase remains in progress. Review Changes and recovery options.").into();
        } else if self.command_succeeded {
            self.summary = tr("Rebase finished; review the refreshed branch history.").into();
        }
        self.paused = self.recovery_pending && waiting;
    }
    /// What finished, once a reviewed cherry-pick or revert is done. Counts and the
    /// branch only: commit subjects stay out of what's logged.
    fn commit_result(&mut self, preview: &CommitPreview) {
        let request = preview.request();
        let (word, done) = match request.operation {
            CommitOperation::Amend => return,
            CommitOperation::CherryPick => (tr("Cherry-pick"), tr("Cherry-picked")),
            CommitOperation::Revert => (tr("Revert"), tr("Reverted")),
        };
        // A failed Abort leaves Git where it was, which isn't Git waiting for you.
        if request.recovery == Some(CommitRecovery::Abort) && self.recovery_pending {
            self.paused = false;
            self.summary = trf!("{word} remains in progress. Review Changes and recovery options.", word);
        }
        if !self.command_succeeded || self.recovery_pending {
            return;
        }
        let branch = match preview.head() {
            Head::Branch { name, .. } => crate::style::display(name),
            _ => tr("your checkout").to_owned(),
        };
        self.summary = match request.recovery {
            None => trn!(
                request.targets.len(), "{done} {n} commit on {branch}", "{done} {n} commits on {branch}",
                done, branch
            ),
            Some(CommitRecovery::Abort) if !preview.is_sequence() => trf!("{word} aborted. {branch} didn't move", word, branch),
            Some(CommitRecovery::Abort) if !preview.rewinds() => trf!("{word} ended. {branch} stayed where it was, because it moved by hand", word, branch),
            Some(CommitRecovery::Abort) => match preview.original_commit() {
                Some(commit) => trf!("{word} aborted. {branch} is back at {id}", word, branch, id = &commit.id.as_str()[..7]),
                None => trf!("{word} aborted", word),
            },
            Some(_) => trf!("{word} finished on {branch}", word, branch),
        };
    }
    /// What finished, by name, once a reviewed rebase is done.
    fn rebase_result(&mut self, preview: &RebasePreview) {
        if preview.action() == RebaseAction::Abort && self.recovery_pending {
            self.paused = false;
            self.summary = tr("Rebase remains in progress. Review Changes and recovery options.").into();
        }
        if !self.command_succeeded || self.recovery_pending {
            return;
        }
        let branch = String::from_utf8_lossy(preview.branch());
        let short = |id: &ObjectId| id.as_str()[..7].to_owned();
        self.summary = match preview.action() {
            RebaseAction::Abort => trf!("Rebase aborted. {branch} is back at {id}.", branch, id = short(preview.original())),
            _ => match (preview.target(), preview.onto()) {
                ("", Some(onto)) => trf!("{branch} is on top of {target}.", branch, target = short(onto)),
                (target, Some(_)) => trf!("{branch} is on top of {target}.", branch, target = crate::rebase::target_name(target)),
                (_, None) => trf!("{branch} is rewritten from its first commit.", branch),
            },
        };
    }
    fn mail_import(&mut self, report: MailImportReport, preview: &MailImportPreview) {
        self.recovery_pending=report.state.as_ref().is_ok_and(|s|s.mail_import);
        let conflicts=report.write.status.as_ref().map_or(0,|s|s.entries.iter().filter(|e|e.kind==EntryKind::Unmerged).count());
        let stopped=report.state.as_ref().ok().and_then(|s|s.step.clone());
        self.details.push(trf!("Original tip retained at {reference}. Nothing was pushed.", reference = report.recovery_reference));
        if let Some(path)=report.backup{self.details.push(trf!("Tracked resolution copies and the staged patch are retained in {path}. Read manifest.log before restoring any file.", path = path.display()));}
        self.write(report.write);self.observe(tr("Refresh import state"),report.state);self.observe(tr("Record import recovery"),report.journal_result);
        let branch=preview.branch_display();
        // Git waiting at a patch, as opposed to a step that failed where it stood.
        let moved_on=stopped.as_ref().is_some_and(|s|s.at>preview.current());
        let waiting=preview.action()==MailImportAction::Start||(preview.action()!=MailImportAction::Abort&&(conflicts>0||moved_on));
        if self.recovery_pending&&waiting {
            self.paused=true;
            self.summary=paused_line(tr("patch"),stopped.as_ref(),conflicts);
        } else if self.recovery_pending {
            self.summary=stopped.as_ref().map_or_else(||tr("Git didn't finish this step.").to_owned(),|s|trf!("Git didn't finish this step. Still at patch {at} of {total}.", at = s.at, total = s.total));
        } else if self.command_succeeded {
            self.summary=match preview.action() {
                MailImportAction::Start => trn!(
                    preview.entries().len(), "{n} commit imported on {branch}", "{n} commits imported on {branch}", branch
                ),
                MailImportAction::Abort=>trf!("Import aborted. {branch} is back at {id}.", branch, id = &preview.original().as_str()[..7]),
                _=>trf!("Import finished on {branch}", branch),
            };
        }
    }
    fn recovery(&mut self, report: RecoveryWriteReport, preview: &RecoveryPreview) {
        let branch = report.write.operation == WriteOperation::CreateBranch;
        if let Ok(status) = &report.write.status {
            match &status.head {
                Head::Branch { target, .. } | Head::Detached { target } => self
                    .details
                    .push(trf!("Observed HEAD after the attempt: {target}", target)),
                Head::Unborn { .. } => self
                    .details
                    .push(tr("Observed HEAD has no commit after the attempt.").into()),
            }
        }
        self.write(report.write);
        self.observe(tr("Refresh branches"), report.branches);
        let verified = self
            .observe(tr("Verify recovery result"), report.verification)
            .is_some();
        if verified && let RecoveryAction::Branch(name) = preview.action() {
            self.details.push(trf!(
                "Verified recovery branch {name} at {id}. The original checkout and tracked state match the preview.",
                name, id = preview.target().id
            ));
        }
        if let Some(reference) = report.recovery_reference {
            self.details.push(trf!("Original committed tip retained at {reference}. Create a recovery branch there to inspect it; this does not restore uncommitted edits.", reference));
        }
        if let Some(failure) = report.failure {
            self.details
                .push(format!("[{}] {}", failure.code(), failure.guidance()));
        }
        if self.command_succeeded && verified {
            self.summary = if branch {
                tr("Recovery branch created. Its target, original checkout and tracked state were verified.")
            } else {
                tr("Recovery command completed and its resulting refs/index were verified.")
            }.into();
        } else {
            self.summary = if branch && verified {
                tr("The recovery branch exists at the reviewed commit, although Git did not confirm completion. Inspect that branch instead of retrying creation.")
            } else {
                tr("Recovery needs review. Inspect the refreshed history and files before retrying; cancellation is not rollback.")
            }.into();
            self.recovery_pending = true;
            if verified && !branch {
                self.details.push(tr("The observed refs/index already match the reviewed result, although Git did not confirm completion. Do not repeat the operation blindly.").into());
            }
        }
    }
    fn history_index(&mut self, report: HistoryIndexReport, change: HistoryIndexChange) {
        let phase = match change {
            HistoryIndexChange::Write { .. } => tr(crate::history_index::WRITE_PHASE),
            HistoryIndexChange::Remove => tr("Remove the commit index"),
            HistoryIndexChange::OnFetch(_) => tr("Save the fetch setting"),
        };
        self.command_succeeded = self.observe(phase, report.result).is_some();
        self.observe(tr("Read the commit index"), report.index);
        self.summary = match (change, self.command_succeeded) {
            (HistoryIndexChange::Write { .. }, true) => tr("Commit index written. Commits, branches and files are as they were."),
            (HistoryIndexChange::Write { .. }, false) => tr("The commit index was not written. Commits, branches and files are as they were."),
            (HistoryIndexChange::Remove, true) => tr("Commit index removed."),
            (HistoryIndexChange::Remove, false) => tr("The commit index was not removed."),
            (HistoryIndexChange::OnFetch(true), true) => tr("Rocket keeps the commit index up to date after fetches."),
            (HistoryIndexChange::OnFetch(false), true) => tr("Rocket no longer updates the commit index after fetches."),
            (HistoryIndexChange::OnFetch(_), false) => tr("The fetch setting was not saved."),
        }
        .into();
    }
    fn bisect(&mut self, report: BisectWriteReport) {
        let inspection_failed =
            report.session.is_err() || report.state.is_err() || report.status.is_err();
        self.recovery_pending =
            report.session.as_ref().is_ok_and(|s| s.is_some()) || inspection_failed;
        if let Some(failure) = report.failure {
            self.details
                .push(format!("[{}] {}", failure.code(), failure.guidance()));
        }
        let observed = report.session.as_ref().ok().and_then(|s| s.as_ref());
        let phase = observed.map(|s| s.phase);
        if let Some(s) = observed {
            self.details.push(trn!(
                s.candidates.len(),
                "{n} candidates remain. Original committed checkout retained at {reference}.",
                "{n} candidates remain. Original committed checkout retained at {reference}.",
                reference = s.recovery_reference
            ));
        }
        self.command(report.result);
        self.observe(tr("Refresh changes"), report.status);
        self.observe(tr("Refresh operation"), report.state);
        self.observe(tr("Inspect bisect session"), report.session);
        self.summary = if inspection_failed {
            tr("Bisect outcome needs review because repository refresh was incomplete. Refresh the session before another action.")
        } else if !self.command_succeeded {
            tr("Bisect step needs review. Refresh the session; a decision or checkout may already be recorded. Cancellation is not rollback.")
        } else { match phase {
            Some(BisectPhase::Found) => tr("First bad commit found. Inspect it, then restore the original checkout."),
            Some(BisectPhase::Inconclusive) => tr("Bisect is inconclusive: skipped revisions leave multiple possible first bad commits."),
            Some(BisectPhase::Testing) => tr("Revision checked out. Test it, then review Good, Bad or Skip."),
            Some(_) => tr("Bisect requires recovery. Refresh and inspect the session."),
            None => tr("Original checkout restored and bisect state cleared."),
        }}.into();
    }
    fn commit_action(&mut self, report: CommitWriteReport) {
        self.recovery_pending = report.state.as_ref().is_ok_and(|state| !state.is_idle());
        let conflicts = report.write.status.as_ref().map_or(0, |s| s.entries.iter().filter(|e| e.kind == EntryKind::Unmerged).count());
        let stopped = report.state.as_ref().ok().and_then(|s| s.step.as_ref().filter(|step| step.total > 1).cloned());
        // Git waiting for you, as opposed to a step that failed where it stood.
        let waiting = matches!(report.failure, Some(CommitFailure::ConflictsRemain | CommitFailure::EmptyChange));
        if let Some(failure) = report.failure {
            self.details
                .push(format!("[{}] {}", failure.code(), failure.guidance()));
        }
        if let Some(reference) = report.recovery_reference {
            self.details.push(trf!("Commit retained at {reference}. You can create a branch at this reference to inspect or recover it.", reference));
        }
        self.write(report.write);
        self.observe(tr("Refresh operation"), report.state);
        self.observe(tr("Refresh branches"), report.branches);
        self.observe(tr("Clean sequence review"), report.journal_cleanup);
        self.paused = self.recovery_pending && waiting;
        if self.paused {
            self.summary = paused_line(tr("commit"), stopped.as_ref(), conflicts);
        }
        if self.recovery_pending {
            self.details.push(tr("Operation remains in progress. Review Changes, resolve and stage conflicts, then Continue; use Skip or Abort only after reviewing the discarded changes.").into());
        }
    }
}
impl Backend {
    pub(crate) fn integration<T>(&self, operation: &str, run: impl FnOnce(&GitClient) -> Result<T>) -> Result<T> {
        self.request(operation, false, |client| run(&client))
    }
    pub fn bisect_session(
        &self,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<Option<BisectSession>> {
        self.request("bisect", false, |git| {
            git.open(path, cancel)?.bisect_session(cancel)
        })
    }
    pub fn bisect_preview(
        &self,
        path: &Path,
        action: BisectAction,
        good: &str,
        bad: &str,
        cancel: &CancellationToken,
    ) -> Result<BisectPreview> {
        self.request("bisect-preview", false, |git| {
            git.open(path, cancel)?
                .preview_bisect(action, good, bad, cancel)
        })
    }
    pub fn bisect_auto_preview(&self,path:&Path,good:&str,bad:&str,command:&BisectTestCommand,c:&CancellationToken)->Result<BisectAutoPreview>{
        self.request("bisect-auto-preview",false,|git|git.open(path,c)?.preview_bisect_auto(good,bad,command,c))
    }
    pub fn bisect_tests(&self,path:&Path,c:&CancellationToken)->Result<Vec<BisectTestResult>>{
        self.request("bisect-tests",false,|git|git.open(path,c)?.bisect_test_history(c))
    }
    pub fn atomic_push_preview(&self,path:&Path,remote:&[u8],selection:&[AtomicPushSelection],c:&CancellationToken)->Result<AtomicPushPreview>{self.request("atomic-push-preview",true,|git|git.open(path,c)?.preview_atomic_push(remote,selection,c))}
    pub fn workflow_preview(&self,path:&Path,request:crate::workflows::Request,c:&CancellationToken)->Result<crate::workflows::Review>{
        use crate::workflows::{Request,Review};
        self.request("workflow-preview",true,|git|{let repo=git.open(path,c)?;Ok(match request{
            Request::StashApply(review, selected)=>Review::StashApply(repo.preview_stash_apply(&review,&selected,c)?),
            Request::StashSnapshot(message,untracked)=>Review::StashSnapshot(repo.preview_stash_snapshot(&message,untracked,c)?),
            Request::IgnoreTracked(paths)=>Review::IgnoreTracked(repo.preview_ignore_tracked(&paths,c)?),
            Request::FastForward=>Review::FastForward(repo.preview_fast_forward_branches(c)?),
            Request::RenameRemote(name,new)=>{let remote=repo.remotes(c)?.into_iter().find(|r|r.name==name).ok_or_else(||Error::InvalidInput(tr("Remote changed; reopen the review.").into()))?;Review::RenameRemote(repo.preview_remote_rename(&remote,new.as_bytes(),c)?)},
            Request::StashControl(action)=>Review::StashControl(repo.preview_stash_control(action,c)?),
            Request::SubmoduleBatch(paths,root)=>Review::SubmoduleBatch(repo.preview_submodule_batch(&paths,root.as_deref(),c)?),
            Request::Branch(kind,base,options)=>Review::Branch(Box::new(repo.preview_branch_workflow_with_options(kind,&base,options,c)?)),
            Request::Prune(remote)=>Review::Prune(repo.preview_remote_cleanup(&remote,c)?),
            Request::Delete(remote,branch)=>Review::Delete(repo.preview_remote_branch_delete(&remote,&branch,c)?),
            Request::Rename(entry,name)=>Review::Rename(repo.preview_stash_rename(&entry,&name,c)?),
            Request::Saved(action)=>Review::Saved(repo.preview_saved_work(action,c)?),
            Request::CommitPush(message,remote,destination)=>Review::CommitPush(repo.preview_commit_push(&message,&remote,&destination,c)?),
            Request::Lfs(remote,scope)=>Review::Lfs(repo.preview_lfs_prune(&remote,scope.as_ref(),c)?),
        })})
    }
    pub fn stash_selection_preview(&self,path:&Path,review:&ChangeReview,selected:&[usize],message:&str,c:&CancellationToken)->Result<StashSelectionPreview>{
        self.request("stash-selection-preview",false,|git|git.open(path,c)?.preview_stash_selection(review,selected,message,c))
    }
    pub fn merge_preview_options(&self,path:&Path,target:&str,mode:MergeMode,unrelated:bool,c:&CancellationToken)->Result<MergePreview>{
        self.request("merge-preview",false,|git|git.open(path,c)?.preview_merge_allow_unrelated(target,mode,unrelated,c))
    }
    pub fn ignore_snapshot(&self,path:&Path,c:&CancellationToken)->Result<IgnoreSnapshot>{self.request("ignore-read",false,|git|git.open(path,c)?.ignore_snapshot(c))}
    pub fn ignore_preview(&self,path:&Path,s:&IgnoreSnapshot,text:&str,c:&CancellationToken)->Result<IgnorePreview>{self.request("ignore-preview",false,|git|git.open(path,c)?.preview_ignore(s,text,c))}
    pub fn force_push_preview(
        &self,
        path: &Path,
        remote: &[u8],
        local: &[u8],
        destination: &[u8],
        cancel: &CancellationToken,
    ) -> Result<ForcePushPreview> {
        self.request("force-push-preview", true, |git| {
            git.open(path, cancel)?
                .preview_force_push(remote, local, destination, cancel)
        })
    }
    pub fn pull_preview(
        &self,
        path: &Path,
        fetched: &PullFetched,
        strategy: PullStrategy,
        cancel: &CancellationToken,
    ) -> Result<PullPreview> {
        self.request("pull-preview", false, |git| {
            git.open(path, cancel)?
                .preview_pull(fetched, strategy, cancel)
        })
    }
    pub fn merge_preview(
        &self,
        path: &Path,
        target: &str,
        mode: MergeMode,
        cancel: &CancellationToken,
    ) -> Result<MergePreview> {
        self.request("merge-preview", false, |git| {
            git.open(path, cancel)?.preview_merge(target, mode, cancel)
        })
    }
    pub fn submodule_action_preview(
        &self,
        path: &Path,
        action: &SubmoduleAction,
        fixture_root: Option<&Path>,
        cancel: &CancellationToken,
    ) -> Result<SubmoduleActionPreview> {
        self.request("submodule-action-preview", true, |git| {
            let repo = git.open(path, cancel)?;
            if let Some(root) = fixture_root {
                repo.preview_submodule_action_local(action, root, cancel)
            } else {
                repo.preview_submodule_action(action, cancel)
            }
        })
    }
    pub fn worktrees(&self, path: &Path, cancel: &CancellationToken) -> Result<Vec<WorktreeEntry>> {
        self.request("worktrees", false, |git| {
            git.open(path, cancel)?.worktrees(cancel)
        })
    }
    pub fn lfs_status(&self, path: &Path, cancel: &CancellationToken) -> Result<LfsStatus> {
        self.request("lfs-status", false, |git| {
            git.open(path, cancel)?.lfs_status(cancel)
        })
    }
    pub fn lfs_locks(
        &self,
        path: &Path,
        remote: &str,
        scope: Option<&LfsSourceScope>,
        cancel: &CancellationToken,
    ) -> Result<LfsLocks> {
        self.request("lfs-locks", true, |git| {
            git.open(path, cancel)?.lfs_locks(remote, scope, cancel)
        })
    }
    pub fn lfs_lock_preview(
        &self,
        path: &Path,
        remote: &str,
        action: LfsLockAction,
        scope: Option<&LfsSourceScope>,
        cancel: &CancellationToken,
    ) -> Result<LfsLockPreview> {
        self.request("lfs-lock-preview", true, |git| {
            git.open(path, cancel)?
                .preview_lfs_lock(remote, action, scope, cancel)
        })
    }
    pub fn lfs_preview(
        &self,
        path: &Path,
        action: LfsAction,
        source_scope: Option<&LfsSourceScope>,
        cancel: &CancellationToken,
    ) -> Result<LfsPreview> {
        self.request("lfs-preview", false, |git| {
            git.open(path, cancel)?
                .preview_lfs_scoped(action, source_scope, cancel)
        })
    }
    pub fn submodules(
        &self,
        path: &Path,
        cancel: &CancellationToken,
    ) -> Result<Vec<SubmoduleEntry>> {
        self.request("submodules", false, |git| {
            git.open(path, cancel)?.submodules(cancel)
        })
    }
    pub fn submodule_preview(
        &self,
        path: &Path,
        entry: &SubmoduleEntry,
        cancel: &CancellationToken,
    ) -> Result<SubmodulePreview> {
        self.request("submodule-preview", false, |git| {
            git.open(path, cancel)?.preview_submodule(entry, cancel)
        })
    }
    pub fn submodule_open(
        &self,
        path: &Path,
        entry: &SubmoduleEntry,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        self.request("submodule-open", false, |git| {
            git.open(path, cancel)?.open_submodule(entry, cancel)
        })
    }
    pub fn worktree_create_preview(
        &self,
        path: &Path,
        destination: &Path,
        checkout: WorktreeCheckout,
        start: &str,
        cancel: &CancellationToken,
    ) -> Result<WorktreePreview> {
        self.request("worktree-preview", false, |git| {
            git.open(path, cancel)?
                .preview_create_worktree(destination, checkout, start, cancel)
        })
    }
    pub fn worktree_remove_preview(
        &self,
        path: &Path,
        entry: &WorktreeEntry,
        cancel: &CancellationToken,
    ) -> Result<WorktreePreview> {
        self.request("worktree-preview", false, |git| {
            git.open(path, cancel)?
                .preview_remove_worktree(entry, cancel)
        })
    }
    pub fn worktree_maintenance_preview(
        &self,
        path: &Path,
        kind: WorktreeMaintenance,
        entry: &WorktreeEntry,
        destination: &Path,
        cancel: &CancellationToken,
    ) -> Result<WorktreePreview> {
        self.request("worktree-preview", false, |git| {
            git.open(path, cancel)?
                .preview_maintain_worktree(kind, entry, destination, cancel)
        })
    }
    pub fn worktree_open(
        &self,
        path: &Path,
        entry: &WorktreeEntry,
        cancel: &CancellationToken,
    ) -> Result<PathBuf> {
        self.request("worktree-open", false, |git| {
            git.open(path, cancel)?.open_worktree(entry, cancel)
        })
    }
    pub fn signing(&self, path: &Path, cancel: &CancellationToken) -> Result<RepositorySigning> {
        self.request("signing-read", false, |git| {
            git.open(path, cancel)?.signing(cancel)
        })
    }
    pub fn verify_signature(
        &self,
        path: &Path,
        target: &SignatureTarget,
        cancel: &CancellationToken,
    ) -> Result<SignatureVerification> {
        self.request("signature-verify", false, |git| {
            git.open(path, cancel)?.verify_signature(target, cancel)
        })
    }
    pub fn create_signed_tag_preview(
        &self,
        path: &Path,
        name: &str,
        target: &str,
        message: &str,
        cancel: &CancellationToken,
    ) -> Result<TagPreview> {
        self.request("tag-preview", false, |git| {
            git.open(path, cancel)?
                .preview_signed_tag(name, target, message, cancel)
        })
    }
    pub fn tags_ordered(
        &self,
        path: &Path,
        limit: usize,
        order: TagOrder,
        cancel: &CancellationToken,
    ) -> Result<TagPage> {
        self.request("tags", false, |git| {
            git.open(path, cancel)?.tags_ordered(limit, order, cancel)
        })
    }
    pub fn remote_tags(
        &self,
        path: &Path,
        remote: &[u8],
        cancel: &CancellationToken,
    ) -> Result<RemoteTagSnapshot> {
        self.request("remote-tags", true, |git| {
            git.open(path, cancel)?.remote_tags(remote, cancel)
        })
    }
    pub fn remote_tag_preview(
        &self,
        path: &Path,
        snapshot: &RemoteTagSnapshot,
        name: &[u8],
        action: RemoteTagAction,
        cancel: &CancellationToken,
    ) -> Result<RemoteTagPreview> {
        self.request("remote-tag-preview", true, |git| {
            git.open(path, cancel)?
                .preview_remote_tag(snapshot, name, action, cancel)
        })
    }
    pub fn inspect_tag(
        &self,
        path: &Path,
        entry: &TagEntry,
        cancel: &CancellationToken,
    ) -> Result<TagDetails> {
        self.request("tag-inspect", false, |git| {
            git.open(path, cancel)?.inspect_tag(entry, cancel)
        })
    }
    pub fn create_tag_preview(
        &self,
        path: &Path,
        name: &str,
        target: &str,
        message: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<TagPreview> {
        self.request("tag-preview", false, |git| {
            git.open(path, cancel)?
                .preview_create_tag(name, target, message, cancel)
        })
    }
    /// Fetch every remote without prompting; see `Repository::fetch_all_quietly`.
    pub fn fetch_all_quietly(
        &self,
        path: &Path,
        tags: FetchTags,
        cancel: &CancellationToken,
    ) -> Result<QuietFetchReport> {
        self.request("auto-fetch", true, |git| {
            git.open(path, cancel)?.fetch_all_quietly(tags, cancel)
        })
    }
    pub fn delete_tags_preview(
        &self,
        path: &Path,
        entries: &[TagEntry],
        cancel: &CancellationToken,
    ) -> Result<TagBatchReview<TagPreview>> {
        self.request("tag-preview", false, |git| {
            git.open(path, cancel)?.preview_delete_tags(entries, cancel)
        })
    }
    pub fn publish_tags_preview(
        &self,
        path: &Path,
        snapshot: &RemoteTagSnapshot,
        names: &[Vec<u8>],
        cancel: &CancellationToken,
    ) -> Result<TagBatchReview<RemoteTagPreview>> {
        self.request("remote-tag-preview", true, |git| {
            git.open(path, cancel)?
                .preview_publish_tags(snapshot, names, cancel)
        })
    }
    pub fn delete_tag_preview(
        &self,
        path: &Path,
        entry: &TagEntry,
        cancel: &CancellationToken,
    ) -> Result<TagPreview> {
        self.request("tag-preview", false, |git| {
            git.open(path, cancel)?.preview_delete_tag(entry, cancel)
        })
    }
    pub fn file_edit_preview(
        &self,
        root: &Path,
        path: &RepoPath,
        source: FileEditSource,
        cancel: &CancellationToken,
    ) -> Result<FileEditPreview> {
        self.request("file-preview", false, |git| {
            git.open(root, cancel)?
                .preview_file_edit(path, source, cancel)
        })
    }
    pub fn patch_import_preview(
        &self,
        root: &Path,
        source: &Path,
        cancel: &CancellationToken,
    ) -> Result<PatchPreview> {
        self.request("patch-preview", false, |git| {
            git.open(root, cancel)?.preview_patch_import(source, cancel)
        })
    }
    /// Repository Statistics: commit activity of HEAD or of all branches.
    pub fn commit_activity(
        &self,
        root: &Path,
        scope: &ActivityScope,
        cancel: &CancellationToken,
    ) -> Result<CommitActivity> {
        self.request("commit-activity", false, |git| {
            git.open(root, cancel)?.commit_activity(scope, cancel)
        })
    }
    /// Repository Statistics: the files at HEAD with their changes since `since`.
    pub fn activity_treemap(
        &self,
        root: &Path,
        since: Option<i64>,
        cancel: &CancellationToken,
    ) -> Result<ActivityTreemap> {
        self.request("activity-treemap", false, |git| {
            git.open(root, cancel)?.activity_treemap(since, cancel)
        })
    }
    /// Review a patch pasted from the clipboard.
    pub fn patch_text_preview(
        &self,
        root: &Path,
        text: &[u8],
        cancel: &CancellationToken,
    ) -> Result<PatchPreview> {
        self.request("patch-preview", false, |git| {
            git.open(root, cancel)?.preview_patch_text(text, cancel)
        })
    }
    pub fn discard_selection_preview(
        &self,
        root: &Path,
        review: &ChangeReview,
        lines: &[usize],
        cancel: &CancellationToken,
    ) -> Result<PatchPreview> {
        self.request("discard-preview", false, |git| {
            git.open(root, cancel)?
                .preview_discard_selection(review, lines, cancel)
        })
    }
    pub fn patch_export_preview(
        &self,
        root: &Path,
        source: PatchExportSource,
        destination: &Path,
        cancel: &CancellationToken,
    ) -> Result<PatchExportPreview> {
        self.request("patch-export-preview", false, |git| {
            git.open(root, cancel)?
                .preview_patch_export(source, destination, cancel)
        })
    }
    pub fn file_backups(&self, root: &Path, cancel: &CancellationToken) -> Result<Vec<FileBackup>> {
        self.request("file-backups", false, |git| {
            git.open(root, cancel)?.file_backups(cancel)
        })
    }
    pub fn patch_series_preview(&self, root: &Path, first: &str, last: &str, destination: &Path, cancel: &CancellationToken) -> Result<PatchSeriesPreview> {
        self.request("patch-series-preview", false, |git| git.open(root, cancel)?.preview_patch_series_between(first, last, destination, cancel))
    }
    pub fn reflog_scoped(
        &self,
        path: &Path,
        scope: ReflogScope,
        limit: usize,
        cancel: &CancellationToken,
    ) -> Result<ReflogPage> {
        // A connectivity check of every object can take minutes in a large repository.
        let long = scope == ReflogScope::Unreachable;
        self.request("reflog", long, |git| {
            git.open(path, cancel)?.reflog_scoped(scope, limit, cancel)
        })
    }
    pub fn lost_commits(
        &self,
        path: &Path,
        cancel: &CancellationToken,
        progress: &std::sync::mpsc::SyncSender<LostCommitProgress>,
    ) -> Result<LostCommitScan> {
        self.request("lost-commits", true, |git| {
            git.open(path, cancel)?
                .scan_lost_commits(cancel, Some(progress))
        })
    }
    pub fn lost_recovery_preview(
        &self,
        path: &Path,
        scan: &LostCommitScan,
        target: &ObjectId,
        name: &str,
        cancel: &CancellationToken,
    ) -> Result<RecoveryPreview> {
        self.request("lost-recovery-preview", false, |git| {
            git.open(path, cancel)?
                .preview_lost_recovery(scan, target, name, cancel)
        })
    }
    pub fn recovery_preview(
        &self,
        path: &Path,
        target: &ObjectId,
        action: RecoveryAction,
        cancel: &CancellationToken,
    ) -> Result<RecoveryPreview> {
        self.request("recovery-preview", false, |git| {
            git.open(path, cancel)?
                .preview_recovery(target, action, cancel)
        })
    }
    pub fn rebase_preview(
        &self,
        root: &Path,
        action: RebaseAction,
        target: &str,
        cancel: &CancellationToken,
    ) -> Result<RebasePreview> {
        self.request("rebase-preview", false, |git| {
            git.open(root, cancel)?
                .preview_rebase(action, target, cancel)
        })
    }
    /// Read-only review of a numbered mail folder or the retained import state.
    pub fn mail_import_preview(&self,root:&Path,action:MailImportAction,folder:&Path,cancel:&CancellationToken)->Result<MailImportPreview>{
        self.request("series-preview",false,|git|{let repo=git.open(root,cancel)?;if action==MailImportAction::Start{repo.preview_mail_import(folder,cancel)}else{repo.preview_mail_recovery(action,cancel)}})
    }
    pub fn preserving_rebase_preview(&self, root: &Path, target: &str, cancel: &CancellationToken) -> Result<RebasePreview> {
        self.request("rebase-preview", false, |git| git.open(root,cancel)?.preview_rebase_preserving_merges(target,cancel))
    }
    /// An interactive rebase of the whole current branch, from its root commit.
    pub fn root_rebase_preview(
        &self,
        root: &Path,
        cancel: &CancellationToken,
    ) -> Result<RebasePreview> {
        self.request("rebase-preview", false, |git| {
            git.open(root, cancel)?.preview_root_rebase(cancel)
        })
    }
    pub fn identity(&self, root: &Path, cancel: &CancellationToken) -> Result<RepositoryIdentity> {
        self.request("identity-read", false, |git| {
            git.open(root, cancel)?.identity(cancel)
        })
    }
    pub fn preview_undo(&self, root: &Path, record: &UndoCommit, cancel: &CancellationToken) -> Result<UndoCommitPreview> {
        self.request("undo-preview", false, |git| git.open(root, cancel)?.preview_undo_commit(record, cancel))
    }
    /// Delete branches: what Git's ordinary deletion would accept now.
    pub fn branch_merge_states(
        &self,
        root: &Path,
        names: &[Vec<u8>],
        cancel: &CancellationToken,
    ) -> Result<Vec<BranchMergeState>> {
        self.request("branch-merge-state", false, |git| {
            git.open(root, cancel)?.branch_merge_states(names, cancel)
        })
    }
    /// Push: what pushing `branch` to `remote`'s `destination` would send, as of the
    /// last fetch.
    pub fn push_outlook(
        &self,
        root: &Path,
        branch: &[u8],
        remote: &[u8],
        destination: &[u8],
        cancel: &CancellationToken,
    ) -> Result<PushOutlook> {
        self.request("push-outlook", false, |git| {
            git.open(root, cancel)?
                .push_outlook(branch, remote, destination, cancel)
        })
    }
    /// Reflog & recovery: the selected entry's commit, before any recovery is chosen.
    pub fn recovery_details(
        &self,
        root: &Path,
        target: &ObjectId,
        cancel: &CancellationToken,
    ) -> Result<RecoveryDetails> {
        self.request("recovery-preview", false, |git| {
            git.open(root, cancel)?.recovery_details(target, cancel)
        })
    }
    /// Worktrees: each working folder's changes and last commit.
    pub fn worktree_statuses(
        &self,
        root: &Path,
        entries: &[WorktreeEntry],
        cancel: &CancellationToken,
    ) -> Result<Vec<WorktreeStatus>> {
        self.request("worktrees", false, |git| {
            git.open(root, cancel)?.worktree_statuses(entries, cancel)
        })
    }
    /// Reflog & recovery: which of the listed commits no branch reaches.
    pub fn off_branches(
        &self,
        root: &Path,
        ids: &[ObjectId],
        cancel: &CancellationToken,
    ) -> Result<Option<std::collections::HashSet<ObjectId>>> {
        self.request("reflog", false, |git| {
            git.open(root, cancel)?.off_branches(ids, cancel)
        })
    }
    pub fn issue_link_settings(
        &self,
        root: &Path,
        cancel: &CancellationToken,
    ) -> Result<IssueLinkSettings> {
        self.request("issue-links-read", false, |git| {
            git.open(root, cancel)?.issue_link_settings(cancel)
        })
    }
    /// Display reads reuse the open repository's verified client. The rules
    /// themselves are still read fresh, including Git's effective includes.
    pub(crate) fn issue_link_settings_for(
        &self,
        repository: &Repository,
        cancel: &CancellationToken,
    ) -> Result<IssueLinkSettings> {
        self.log.request("issue-links-read", |log| {
            repository.with_log(log.clone()).issue_link_settings(cancel)
        })
    }
    /// Test connection for a remote URL typed in a repository's remote dialog.
    pub fn check_remote(
        &self,
        root: &Path,
        url: &[u8],
        cancel: &CancellationToken,
    ) -> Result<RemoteCheck> {
        self.request("remote-check", false, |git| {
            git.open(root, cancel)?.check_remote(url, cancel)
        })
    }
    /// Test connection for a clone source, outside every repository.
    pub fn check_clone_source(
        &self,
        source: &CloneSource,
        cancel: &CancellationToken,
    ) -> Result<RemoteCheck> {
        self.request("remote-check", false, |git| {
            git.check_clone_source(source, &std::env::temp_dir(), cancel)
        })
    }
    pub fn gitflow_state(&self, root: &Path, cancel: &CancellationToken) -> Result<GitFlowState> {
        self.request("gitflow-read", false, |git| {
            git.open(root, cancel)?.gitflow_state(cancel)
        })
    }
    pub fn gitflow_init_preview(
        &self,
        root: &Path,
        config: &GitFlowConfig,
        cancel: &CancellationToken,
    ) -> Result<GitFlowInitPreview> {
        self.request("gitflow-init-preview", false, |git| {
            git.open(root, cancel)?.preview_gitflow_init(config, cancel)
        })
    }
    pub fn gitflow_start_preview(
        &self,
        root: &Path,
        kind: GitFlowKind,
        name: &str,
        base: Option<&str>,
        cancel: &CancellationToken,
    ) -> Result<GitFlowStartPreview> {
        self.request("gitflow-start-preview", false, |git| {
            git.open(root, cancel)?
                .preview_gitflow_start(kind, name, base, cancel)
        })
    }
    pub fn gitflow_finish_preview(
        &self,
        root: &Path,
        branch: &str,
        options: &GitFlowFinishOptions,
        cancel: &CancellationToken,
    ) -> Result<GitFlowFinishPreview> {
        self.request("gitflow-finish-preview", false, |git| {
            git.open(root, cancel)?
                .preview_gitflow_finish(branch, options, cancel)
        })
    }
    /// A commit message draft from the staged changes, through Claude Code. Its own
    /// timeout applies, not the 30-second Git limit.
    pub fn commit_draft(
        &self,
        root: &Path,
        request: &DraftRequest,
        cancel: &CancellationToken,
    ) -> Result<CommitDraft> {
        self.request("commit-draft", false, |git| {
            git.open(root, cancel)?
                .draft_commit_message(request, cancel)
        })
    }
    pub fn commit_template(
        &self,
        root: &Path,
        cancel: &CancellationToken,
    ) -> Result<Option<CommitTemplate>> {
        self.request("commit-template", false, |git| {
            git.open(root, cancel)?.commit_template(cancel)
        })
    }
    pub fn forge_connect(&self, config: ForgeConfig, username: &str, token: &str, cancel: &CancellationToken) -> Result<ForgeSession> {
        self.request("hosting-connect", false, |git| git.forge_session(config, username, token, cancel))
    }
    /// A GitLab or Gitea session without an account, for Explore's public search.
    pub fn forge_public(&self, config: ForgeConfig) -> Result<ForgeSession> {
        self.client.forge_public_session(config)
    }
    pub fn forge_browser_connect(&self, config: ForgeConfig, cancel: &CancellationToken) -> Result<(ForgeSession,String)> {
        self.request("hosting-browser-sign-in", true, |git| git.forge_browser_session(config,cancel))
    }
    pub fn forge_request<T>(&self, operation: &str, session: &ForgeSession, read: impl FnOnce(&ForgeSession) -> Result<T>) -> Result<T> {
        self.log.request(operation, |log| read(&session.with_log(log.clone())))
    }
    pub fn publish_request<T>(&self, operation: &str, root: &Path, session: &ForgeSession, run: impl FnOnce(&Repository, &ForgeSession) -> Result<T>, cancel: &CancellationToken) -> Result<T> {
        self.log.request(operation, |log| {
            let git = self.client.for_request(CommandLimits { timeout: Duration::from_secs(600), ..Default::default() }, log.clone())?;
            run(&git.open(root, cancel)?, &session.with_log(log.clone()))
        })
    }

    /// Sign in with the github.com credential Git's credential helper stores.
    pub fn github_session(
        &self,
        endpoint: GitHubEndpoint,
        interactive: bool,
        cancel: &CancellationToken,
    ) -> Result<GitHubSession> {
        self.request("github-sign-in", false, |git| {
            git.github_session(endpoint, interactive, cancel)
        })
    }
    /// One read through a signed-in session, logged as its own request.
    pub fn github<T>(
        &self,
        operation: &str,
        session: &GitHubSession,
        read: impl FnOnce(&GitHubSession) -> Result<T>,
    ) -> Result<T> {
        self.log
            .request(operation, |log| read(&session.with_log(log.clone())))
    }

    /// Sign in on a preview's refused card: Git's credential helper for `host`.
    pub fn preview_sign_in(&self, host: &str, cancel: &CancellationToken) -> Result<()> {
        self.request("preview-sign-in", false, |git| git.preview_sign_in(host, cancel))
    }

    /// A GitHub session without sign-in, for searching public repositories.
    pub fn github_anonymous(&self, endpoint: GitHubEndpoint) -> Result<GitHubSession> {
        self.client.github_anonymous(endpoint)
    }

    /// Clone `source` as a read-only preview into `slot` and download the files of
    /// its default branch; see `GitClient::open_preview`.
    pub fn open_preview(
        &self,
        source: &CloneSource,
        slot: &PreviewSlot,
        limit: Option<u64>,
        meter: &PreviewDownloads,
        progress: &SyncSender<CloneProgress>,
        cancel: &CancellationToken,
    ) -> Result<PreviewOpened> {
        self.request("preview-open", true, |git| {
            git.open_preview(source, slot, limit, meter, Some(progress), cancel)
        })
    }

    /// Let reads of an opened preview download the file contents they need.
    pub fn register_preview(&self, repository: &Path, meter: Arc<PreviewDownloads>) -> Result<()> {
        self.client.register_preview(repository, meter)
    }

    pub fn unregister_preview(&self, repository: &Path) {
        self.client.unregister_preview(repository);
    }

    /// Keep a preview: download the rest, clone it to `destination` with the verified
    /// clone, and point origin at `url`. Reported like a clone.
    pub fn keep_preview(
        &self,
        preview: PathBuf,
        url: String,
        name: String,
        destination: PathBuf,
        progress: &SyncSender<CloneProgress>,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        self.request("keep-preview", true, |git| {
            let kept = git.keep_preview(&preview, &url, &destination, Some(progress), cancel)?;
            let report = kept.clone;
            let mut out = Outcome::default();
            if let Some(output) = out.observe(tr("Clone"), report.command) {
                out.keep_output(output);
            }
            if let Some(verification) = report.verification {
                out.observe(tr("Verify clone"), verification);
            }
            let published = report
                .publication
                .is_some_and(|result| out.observe(tr("Publish destination"), result).is_some());
            if let Some(repo) = report.repository {
                out.observe(tr("Open repository"), repo);
            }
            if let Some(cleanup) = report.cleanup {
                out.observe(tr("Clean empty workspace"), cleanup);
            }
            let origin = kept
                .origin
                .is_some_and(|result| out.observe(tr("Point origin at the original address"), result).is_some());
            out.command_succeeded = published && origin;
            if published {
                out.summary = if origin {
                    trf!("Kept {name} in {path}", name, path = destination.display())
                } else {
                    trf!("Kept {name} in {path}, but origin still names the preview; set it in Remotes", name, path = destination.display())
                };
                out.open_repository = Some(destination);
            } else {
                out.retained_workspace = Some(report.staging_directory);
                out.summary = tr("The preview was not kept; existing destination files were preserved").into();
            }
            Ok(out)
        })
    }

    pub fn init_repository(
        &self,
        destination: &Path,
        branch: &str,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        self.request("init", false, |git| {
            let report = git.init_repository(destination, branch, cancel)?;
            let mut out = Outcome::default();
            out.observe(tr("Prepare repository"), report.preparation);
            let published = report
                .publication
                .is_some_and(|result| out.observe(tr("Create repository"), result).is_some());
            if let Some(repository) = report.repository {
                out.observe(tr("Open repository"), repository);
            }
            if let Some(cleanup) = report.cleanup
                && out.observe(tr("Clean empty workspace"), cleanup).is_none()
            {
                out.retained_workspace = Some(report.staging_directory.clone());
            }
            out.command_succeeded = published;
            if published {
                out.open_repository = Some(report.destination);
                out.summary =
                    tr("Repository created; existing files preserved and nothing staged").into();
            } else {
                out.retained_workspace = Some(report.staging_directory);
                out.summary = tr("Repository was not created; existing files preserved").into();
            }
            Ok(out)
        })
    }

    /// Resolve a saved shortcut off the UI thread. Does not scan history or mutate Git.
    pub fn library_repository(&self, root: &Path, cancel: &CancellationToken) -> Result<PathBuf> {
        self.request("library-check", false, |client| {
            if !root.is_absolute() { return Err(Error::InvalidInput(tr("Use an absolute repository folder path.").into())); }
            let repository = client.open(root, cancel)?;
            cancel.check()?;
            Ok(repository.info().worktree.clone().unwrap_or_else(|| repository.info().git_dir.clone()))
        })
    }

    /// A saved repository's row in the Repository manager: local reads only, each Git
    /// command limited to `limit`.
    pub fn repository_summary(&self, root: &Path, limit: Duration, cancel: &CancellationToken) -> Result<RepositorySummary> {
        self.log.request("repository-summary", |log| {
            let limits = CommandLimits { timeout: limit, ..Default::default() };
            let repository = self.client.for_request(limits, log.clone())?.open(root, cancel)?;
            repository.summary(SummaryReads { status: true, last_commit: false }, cancel)
        })
    }

    /// Fetch all: one repository fetched by automatic fetch's rules (every remote, no
    /// pruning or merging, never a prompt), logged as its own operation.
    pub fn fetch_all_listed(&self, root: &Path, tags: FetchTags, cancel: &CancellationToken) -> Result<QuietFetchReport> {
        self.request("fetch-all", true, |client| client.open(root, cancel)?.fetch_all_quietly(tags, cancel))
    }

    /// Pull all: one repository's fast-forward pull that never asks for a sign-in,
    /// and how many commits it brought when it moved the branch.
    pub fn pull_ff_only_quietly(&self, root: &Path, cancel: &CancellationToken) -> Result<(PullReport, Option<u64>)> {
        self.request("pull-all", true, |client| {
            let repository = client.open(root, cancel)?;
            let report = repository.pull_ff_only_quietly(cancel)?;
            let commits = match &report.update {
                Some(Ok(update)) if update.kind == PullUpdateKind::FastForward => repository
                    .commits_between(&update.before, &update.fetched, &CancellationToken::new())
                    .ok(),
                _ => None,
            };
            Ok((report, commits))
        })
    }

    pub fn discover(log_path: &Path) -> Result<Self> {
        Self::discover_scoped(log_path, None)
    }
    pub fn discover_scoped(log_path: &Path, scope: Option<TransportScope>) -> Result<Self> {
        Self::discover_selected(log_path, scope, None, &CancellationToken::new())
    }
    pub fn global_identity(&self, cancel: &CancellationToken) -> Result<GlobalIdentity> {
        self.request("global-identity-read", false, |git| git.global_identity(cancel))
    }
    pub fn save_global_identity(&self, expected: &GlobalIdentity, value: &LocalIdentity, cancel: &CancellationToken) -> Result<()> {
        self.request("global-identity-save", false, |git|git.set_global_identity(expected,value,cancel))
    }
    pub fn discover_selected(log_path: &Path, scope: Option<TransportScope>, selected: Option<&Path>, cancel: &CancellationToken) -> Result<Self> {
        let log = DiagnosticLog::open(log_path).map_err(|source| Error::Io {
            action: "open application diagnostics",
            source,
        })?;
        let selected = if scope.is_some() && let Some(requested) = selected {
            // MCP may use the pinned bundle or the first installed Git on PATH,
            // never an arbitrary program supplied by a profile. Resolve metadata
            // only here; client construction verifies the bundle before execution.
            let bundled = rocket_git::managed_git_path()?;
            let resolved = requested.canonicalize().ok();
            if requested == bundled || (resolved.is_some() && resolved == bundled.canonicalize().ok()) {
                // Use the known path, not an alias which could change after this
                // check or bypass bundled verification through a leaf link.
                Some(bundled)
            } else {
                let installed = GitClient::installed_executable().ok();
                if resolved.is_none() || resolved != installed {
                    return Err(Error::InvalidInput("Automation may use only bundled Git or the installed Git discovered on PATH".into()));
                }
                installed
            }
        } else {
            selected.map(Path::to_path_buf)
        };
        let client = GitClient::discover_with_options(selected.as_deref(), CommandLimits::default(), Some(log.clone()), cancel)?.with_transport_scope(scope);
        Ok(Self {
            executable: client.executable().into(),
            version: client.version().into(),
            client,
            display_cache: Default::default(),
            log,
        })
    }
    pub fn set_secret_protection(&self, enabled: bool) {
        self.client.set_secret_protection(enabled);
    }

    pub fn set_guard_ai_api_keys(&self, enabled: bool) {
        self.client.set_guard_ai_api_keys(enabled);
    }
    pub fn set_secret_scan_mib(&self, mib: u64) -> Result<()> {
        self.client.set_secret_scan_mib(mib)
    }
    pub(crate) fn set_push_check(&self, check: Option<Arc<dyn rocket_git::PushCheck>>) -> Result<()> {
        self.client.set_push_check(check)
    }
    /// Fresh welcome-screen HEAD without rediscovering the same Git executable.
    pub fn head(&self, root: &Path, cancel: &CancellationToken) -> Result<Head> {
        self.log.request("head", |log| {
            self.client
                .with_log(log.clone())
                .open(root, cancel)?
                .head(cancel)
        })
    }
    pub(crate) fn request<T>(
        &self,
        operation: &str,
        network: bool,
        run: impl FnOnce(GitClient) -> Result<T>,
    ) -> Result<T> {
        self.log.request(operation, |log| {
            let limits = CommandLimits {
                timeout: Duration::from_secs(if network { 600 } else { 30 }),
                ..Default::default()
            };
            run(self.client.for_request(limits, log.clone())?)
        })
    }
    pub fn snapshot(
        &self,
        root: &Path,
        start: HistoryStart,
        cancel: &CancellationToken,
    ) -> Result<Snapshot> {
        self.snapshot_observed(root, start, cancel, None, false)
    }
    pub fn snapshot_observed(
        &self,
        root: &Path,
        start: HistoryStart,
        cancel: &CancellationToken,
        wake: Option<Arc<dyn Fn() + Send + Sync>>,
        automatic: bool,
    ) -> Result<Snapshot> {
        self.snapshot_ordered(root, start, HistoryOrder::default(), cancel, wake, automatic)
    }
    pub fn snapshot_ordered(&self, root: &Path, start: HistoryStart, order: HistoryOrder,
        cancel: &CancellationToken, wake: Option<Arc<dyn Fn() + Send + Sync>>, automatic: bool,
    ) -> Result<Snapshot> {
        self.read_snapshot(root, (start, order), cancel, wake, automatic, None)
    }

    fn read_snapshot(
        &self, root: &Path, (start, order): (HistoryStart, HistoryOrder),
        cancel: &CancellationToken, wake: Option<Arc<dyn Fn() + Send + Sync>>, automatic: bool,
        saved: Option<std::collections::BTreeMap<PathBuf, crate::worktree_view::History>>,
    ) -> Result<Snapshot> {
        self.log
            .request(if automatic { "auto_refresh" } else { "status" }, |log| {
                let git = self.client.with_log(log.clone());
                let (repo, hint) = if matches!(start, HistoryStart::Head) {
                    git.open_with_head_hint(root, cancel)?
                } else {
                    (git.open(root, cancel)?, None)
                };
                // A subdirectory or another spelling of the path can hide the
                // saved view until Git identifies the canonical checkout.
                let root = repo.info().worktree.as_ref().unwrap_or(&repo.info().git_dir);
                let restored_history = saved.and_then(|mut views| views.remove(root));
                let (start, order) = match &restored_history {
                    Some(view) => (view.start(), view.order),
                    None => (start, order),
                };
                let hint = hint.filter(|_| matches!(start, HistoryStart::Head));
                let mut warnings = Vec::new();
                // Arm before reading. Changes during the snapshot cause a follow-up,
                // including the interval while the old watcher is being replaced.
                let watcher = wake.and_then(|wake| {
                    match log.request("watch", |_| RepositoryWatch::new(repo.info(), wake)) {
                        Ok(watch) => Some(Arc::new(watch)),
                        Err(error) => {
                            warnings.push(trf!(
                                "Automatic refresh unavailable: {reason}. Use F5.",
                                reason = user_error(&error)
                            ));
                            None
                        }
                    }
                });
                let generation = watcher.as_deref().and_then(refresh::Guard::generation);
                fn read<T>(
                    result: Result<T>,
                    phase: &str,
                    warnings: &mut Vec<String>,
                ) -> Option<T> {
                    match result {
                        Ok(value) => Some(value),
                        Err(error) => {
                            warnings.push(format!("{phase}: {}", user_error(&error)));
                            None
                        }
                    }
                }
                // Status is always refreshed, so it can overlap the config read.
                // Record the watcher generation first, and only start reads that
                // can be reused by future refreshes after capturing the config.
                let all_branches = matches!(start, HistoryStart::AllBranches);
                let (status, head, history, branches, remotes, stashes, state, sequence, refresh_guard) =
                    std::thread::scope(|scope| -> Result<_> {
                        let repo = &repo;
                        let status_lane = std::thread::Builder::new()
                            .name("rocket-snapshot-status".into())
                            .spawn_scoped(scope, move || {
                                let mut warnings = Vec::new();
                                let status = if repo.info().worktree.is_some() {
                                    read(repo.status(cancel), tr("Changes"), &mut warnings)
                                } else {
                                    None
                                };
                                let head = status
                                    .as_ref()
                                    .map(|s| s.head.clone())
                                    .or_else(|| read(repo.head(cancel), "HEAD", &mut warnings));
                                (status, head, warnings)
                            })
                            .map_err(|source| Error::Io {
                                action: "start snapshot status worker",
                                source,
                            })?;
                        let refresh_guard = refresh::Guard::capture(repo, generation, cancel)?;
                        let history_lane = std::thread::Builder::new()
                            .name("rocket-snapshot-history".into())
                            .spawn_scoped(scope, move || -> Result<_> {
                                // One branch read feeds both the sidebar and traversal.
                                let branches = all_branches.then(|| repo.branches(cancel));
                                let early = hint.map(|id| {
                                    let page = repo.history_ordered(
                                        HistoryStart::Commit(id.clone()), HISTORY_PAGE_SIZE, order, cancel,
                                    );
                                    (id, page)
                                });
                                let (status, head, mut warnings) =
                                    status_lane.join().map_err(|_| Error::WorkerPanicked)?;
                                cancel.check()?;
                                let history_branches = branches.and_then(|b| read(b, tr("Branches"), &mut warnings));
                                let history = match (&start, &head) {
                                    (HistoryStart::AllBranches, Some(head)) => {
                                        history_branches.as_ref().and_then(|branches| {
                                            let mut tips: Vec<_> = branches.iter().map(|b| b.target.clone()).collect();
                                            if let Head::Branch { target, .. } | Head::Detached { target } = head {
                                                tips.push(target.clone());
                                            }
                                            read(
                                                repo.history_ordered(HistoryStart::Tips(tips), HISTORY_PAGE_SIZE, order, cancel),
                                                tr("History"),
                                                &mut warnings,
                                            )
                                        })
                                    }
                                    (HistoryStart::AllBranches, None) => None,
                                    (HistoryStart::Head, Some(head)) => read(
                                        refresh::head_history(repo, head, early, order, cancel),
                                        tr("History"),
                                        &mut warnings,
                                    ),
                                    _ => read(
                                        repo.history_ordered(start.clone(), HISTORY_PAGE_SIZE, order, cancel),
                                        tr("History"),
                                        &mut warnings,
                                    ),
                                };
                                Ok((status, head, history, history_branches, warnings))
                            })
                            .map_err(|source| Error::Io {
                                action: "start snapshot history worker",
                                source,
                            })?;
                        let refs_lane = std::thread::Builder::new()
                            .name("rocket-snapshot-refs".into())
                            .spawn_scoped(scope, move || {
                                let mut warnings = Vec::new();
                                let branches = if all_branches {
                                    Vec::new()
                                } else {
                                    read(repo.branches(cancel), tr("Branches"), &mut warnings)
                                        .unwrap_or_default()
                                };
                                let remotes = read(
                                    match &refresh_guard {
                                        Some(guard) => guard.remotes(cancel),
                                        None => repo.remotes(cancel),
                                    },
                                    tr("Remotes"), &mut warnings,
                                )
                                    .unwrap_or_default();
                                // A bare repository has no working folder, so no stashes.
                                let stashes = if repo.info().worktree.is_some() {
                                    read(repo.stashes(cancel), tr("Stashes"), &mut warnings)
                                        .unwrap_or_default()
                                } else {
                                    Vec::new()
                                };
                                (branches, remotes, stashes, warnings, refresh_guard)
                            })
                            .map_err(|source| Error::Io {
                                action: "start snapshot reference worker",
                                source,
                            })?;
                        let state = if repo.info().worktree.is_some() {
                            read(
                                repo.operation_state(cancel),
                                tr("Operation state"),
                                &mut warnings,
                            )
                        } else {
                            None
                        };
                        let sequence = if state.as_ref().is_some_and(|s| s.sequencer) {
                            read(
                                repo.commit_sequence(cancel),
                                tr("Commit sequence"),
                                &mut warnings,
                            )
                            .flatten()
                        } else {
                            None
                        };
                        let (status, head, history, history_branches, history_warnings) =
                            history_lane.join().map_err(|_| Error::WorkerPanicked)??;
                        let (branches, remotes, stashes, refs_warnings, refresh_guard) =
                            refs_lane.join().map_err(|_| Error::WorkerPanicked)?;
                        let branches = history_branches.unwrap_or(branches);
                        warnings.extend(history_warnings);
                        warnings.extend(refs_warnings);
                        Ok((
                            status, head, history, branches, remotes, stashes, state, sequence, refresh_guard,
                        ))
                    })?;
                cancel.check()?;
                let ordering = history.as_ref().map(|page| page.ordering);
                // Offer the commit index only where it would help: ordering was slow,
                // there is none, and Git would read one here.
                let history_notice = ordering.is_some_and(|took| took >= crate::history_index::SLOW)
                    && !repo.info().is_shallow
                    && !repo.has_history_index();
                let refresh_guard = refresh_guard.filter(|guard| warnings.is_empty()
                    && head.is_some() && status.is_some()
                    && watcher.as_ref().and_then(|watch| watch.metadata_generation()) == Some(guard.generation)
                    && watcher.as_ref().is_some_and(|watch| watch.is_current().unwrap_or(false)));
                Ok(Snapshot {
                    watcher,
                    refresh_guard,
                    restored_history,
                    info: repo.info().clone(),
                    repository: repo,
                    head,
                    status: status.map(Arc::new),
                    branches,
                    remotes,
                    stashes,
                    state,
                    sequence,
                    history,
                    warnings,
                    ordering,
                    history_notice,
                    slow_loads: u8::from(history_notice),
                })
            })
    }
    /// The commit index as it is now: file checks and three small Git reads.
    pub fn history_index(&self, path: &Path, cancel: &CancellationToken) -> Result<HistoryIndex> {
        self.request("history-index-read", false, |git| git.open(path, cancel)?.history_index(cancel))
    }
    /// Every commit the index would cover. Without an index Git walks the whole
    /// history for this, so it gets the long limit.
    pub fn count_commits(&self, path: &Path, cancel: &CancellationToken) -> Result<u64> {
        self.request("history-index-count", true, |git| git.open(path, cancel)?.count_commits(cancel))
    }
    pub fn history(
        &self,
        repository: &Repository,
        start: HistoryStart,
        cancel: &CancellationToken,
    ) -> Result<HistoryPage> {
        self.log.request("history", |log| {
            repository.with_log(log.clone()).history(start, HISTORY_PAGE_SIZE, cancel)
        })
    }
    pub fn diff(
        &self,
        repository: &Repository,
        options: &DiffOptions,
        cancel: &CancellationToken,
    ) -> Result<crate::diff::Patch> {
        self.tab_diff(repository, options, None, cancel)
    }

    pub(crate) fn tab_diff(
        &self,
        repository: &Repository,
        options: &DiffOptions,
        snapshot: Option<(u64, u64)>,
        cancel: &CancellationToken,
    ) -> Result<crate::diff::Patch> {
        self.log.request("diff", |log| {
            cancel.check()?;
            let repository = repository.with_log(log.clone());
            if let DiffTarget::Commit { id } = &options.target {
                let key = snapshot
                    .filter(|_| !repository.is_preview() && options.paths.is_empty()
                        && options.context_lines == DiffOptions::default().context_lines)
                    .map(|(tab, refresh)| crate::diff::cache::CommitKey { tab, refresh, commit: id.clone() });
                if let Some(patch) = key.as_ref().and_then(|key| self.display_cache.commit(key)) {
                    cancel.check()?;
                    return Ok(patch);
                }
                let (diff, files) = repository.commit_diff_with_files(options, cancel)?;
                cancel.check()?;
                let mut patch = if key.is_some() {
                    crate::diff::Patch::parse_cancellable(&diff.patch, cancel)?
                } else {
                    self.display_cache.parse_cancellable(&diff.patch, cancel)?
                };
                cancel.check()?;
                patch.bind_command_paths(id.clone(), &files);
                let has_gitlinks = patch.load_submodules_for_files(&repository, &files, cancel)?;
                patch.bind_images(files.into_iter().filter(|f| rocket_git::image_path(f.path().as_bytes())).collect());
                cancel.check()?;
                if let Some(key) = key.filter(|_| !has_gitlinks) {
                    self.display_cache.remember_commit(key, &patch);
                }
                return Ok(patch);
            }
            let mut patch = if options.paths.len() == 1
                && matches!(options.target, DiffTarget::Staged | DiffTarget::Unstaged)
            {
                let review = repository.review_change(
                    &options.paths[0],
                    matches!(options.target, DiffTarget::Staged),
                    cancel,
                )?;
                self.display_cache.parse_cancellable(review.patch(), cancel)?.with_review(review)
            } else if options.paths.len() == 2
                && matches!(options.target, DiffTarget::Staged | DiffTarget::Unstaged)
            {
                // The Changes view includes both paths for a rename. Keep the
                // complete requested display, but enable selection only when a
                // sealed single-file review describes exactly that patch. An
                // arbitrary two-file diff must never acquire single-file writes.
                let requested = repository.diff(options, cancel)?.patch;
                let review = repository.review_change(
                    &options.paths[0],
                    matches!(options.target, DiffTarget::Staged),
                    cancel,
                )?;
                if review.patch() == requested {
                    self.display_cache.parse_cancellable(review.patch(), cancel)?.with_review(review)
                } else {
                    self.display_cache.parse_cancellable(&requested, cancel)?
                }
            } else {
                self.display_cache.parse_cancellable(&repository.diff(options, cancel)?.patch, cancel)?
            };
            if patch
                .files
                .iter()
                .any(|f| rocket_git::image_path(f.label.as_bytes()))
                || patch.needs_submodules()
            {
                let files = repository.file_comparisons(options, cancel)?;
                patch.load_submodules_for_files(&repository, &files, cancel)?;
                patch.bind_images(files.into_iter().filter(|f| rocket_git::image_path(f.path().as_bytes())).collect());
            }
            cancel.check()?;
            Ok(patch)
        })
    }
    pub fn search_history(
        &self,
        repository: &Repository,
        start: HistorySearchStart,
        cancel: &CancellationToken,
    ) -> Result<HistorySearchPage> {
        self.log.request("history-search", |log| {
            repository
                .with_log(log.clone())
                .search_history(start, cancel)
        })
    }
    pub fn preview(
        &self,
        repository: &Repository,
        path: &RepoPath,
        cancel: &CancellationToken,
    ) -> Result<crate::diff::Patch> {
        self.log.request("file-preview", |log| {
            let repository = repository.with_log(log.clone());
            if rocket_git::image_path(path.as_bytes()) {
                return Ok(crate::diff::Patch::image_preview(
                    repository.untracked_image(path, cancel)?,
                ));
            }
            let preview = repository.preview_untracked(path, cancel)?;
            if preview.binary || preview.truncated { return Ok(crate::diff::Patch::preview(path, preview)); }
            Ok(crate::diff::Patch::from_review(repository.review_untracked(path, cancel)?))
        })
    }
    pub fn conflict_preview(
        &self,
        repository: &Repository,
        path: &RepoPath,
        stage: u8,
        cancel: &CancellationToken,
    ) -> Result<crate::diff::Patch> {
        self.log.request("conflict-preview", |log| {
            let repository = repository.with_log(log.clone());
            let preview = if stage == 0 { repository.preview_untracked(path, cancel)? } else { repository.conflict_preview(path, stage, cancel)? };
            let mut patch = crate::diff::Patch::preview(path, preview);
            patch.notice = Some(tr("Conflict preview. Edit the working file in your editor or terminal, review it, then mark it resolved.").into());
            Ok(patch)
        })
    }
    pub fn commit_preview(
        &self,
        root: &Path,
        request: CommitActionRequest,
        cancel: &CancellationToken,
    ) -> Result<CommitPreview> {
        self.request("commit-preview", false, |git| {
            git.open(root, cancel)?
                .preview_commit_action(request, cancel)
        })
    }
    pub fn execute(
        &self,
        root: &Path,
        action: &Action,
        progress: &SyncSender<FetchProgress>,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        self.execute_with_force_push_progress(root, action, progress, None, cancel)
    }

    pub(crate) fn execute_with_force_push_progress(
        &self,
        root: &Path,
        action: &Action,
        progress: &SyncSender<FetchProgress>,
        force_push: Option<&SyncSender<ForcePushProgress>>,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        self.execute_with_network_refresh(root, action, progress, force_push, None, cancel)
    }

    pub(crate) fn execute_with_network_refresh(
        &self,
        root: &Path,
        action: &Action,
        progress: &SyncSender<FetchProgress>,
        force_push: Option<&SyncSender<ForcePushProgress>>,
        network: Option<&NetworkRead>,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        // Network work, and rebase plans whose reviewed commands may run tests,
        // get the long command limit instead of the 30-second local one.
        let long = matches!(
            action,
            Action::Fetch(_) | Action::FetchWithTags(..)
                | Action::Pull
                | Action::PullFetch
                | Action::Push { .. }
                | Action::ForcePush(_)
                | Action::AtomicPush(_)
                | Action::RemoteTag(_)
                | Action::RemoteTagBatch(_)
                | Action::Submodule(_)
                | Action::SubmoduleAction(_)
                | Action::UpdateSubmodules(_)
                | Action::Lfs(_)
                | Action::LfsLock(_)
                | Action::Workflow{..}
                // Git reads every commit to write the index, which outlasts 30 seconds
                // in a very large repository.
                | Action::HistoryIndex(HistoryIndexChange::Write { .. })
        ) || matches!(action, Action::Rebase(preview) if preview.runs_commands());
        self.request(
            action.label(),
            long,
            |git| {
                let repo = git.open(root, cancel)?;
                let mut out = Outcome::default();
                if !matches!(action, Action::Bisect(_) | Action::BisectAuto { .. } | Action::RunCommand { .. } | Action::HistoryIndex(_))
                    && repo.is_bisecting(cancel)?
                {
                    return Err(Error::Bisect(BisectFailure::ActiveOperation));
                }
                match action {
                    Action::Stage(paths) => out.write(repo.stage_files(paths, cancel)?),
                    Action::StageAll => out.write(repo.stage_all(cancel)?),
                    Action::Unstage(paths) => out.write(repo.unstage_files(paths, cancel)?),
                    Action::UnstageAll => out.write(repo.unstage_all(cancel)?),
                    Action::ApplyReview(review, lines) => out.write(repo.apply_review(review, lines, cancel)?),
                    Action::MarkResolved(path) => out.write(repo.mark_resolved(path, cancel)?),
                    Action::SaveConflict { preview, text, stage } => out.conflict(repo.save_conflict(preview, text, *stage, cancel)?, *stage),
                    Action::KeepConflictSide { preview, keep } => out.whole_conflict(repo.keep_conflict_side(preview, *keep, cancel)?, *keep),
                    Action::Commit(message) => {
                        let report = repo.commit_with_undo(message, cancel)?;
                        out.undo_commit = report.undo.map(Arc::new);
                        out.write(report.write);
                        if let Some(note) = report.undo_unavailable { out.details.push(note); }
                    },
                    Action::UndoCommit(preview) => {
                        let report = repo.apply_undo_commit(preview, cancel)?;
                        let confirmed = report.verified.is_ok();
                        let command = out.observe(tr("Undo command"), report.result).is_some();
                        let verified = out.observe(tr("Confirm Undo result"), report.verified).is_some();
                        let refreshed = out.observe(tr("Refresh after Undo"), report.status).is_some();
                        out.command_succeeded = confirmed && verified && refreshed;
                        out.recovery_pending = !out.command_succeeded;
                        out.summary = if out.command_succeeded { tr("Commit undone; changes are staged and working files kept.") }
                            else if command { tr("Undo ran; inspect the refreshed result before continuing.") }
                            else { tr("Undo stopped or failed; inspect the branch and recovery details before retrying.") }.into();
                        out.details.push(trf!("Recovery reference (when applied): {reference}", reference = report.recovery_reference));
                    },
                    Action::CommitAction { preview, message } => {
                        out.commit_action(repo.apply_commit_action(preview, message.as_deref(), cancel)?);
                        out.commit_result(preview);
                    }
                    Action::Rebase(preview) => {
                        let report = repo.apply_rebase(preview, cancel)?;
                        out.update_refs(preview, &report);
                        out.rebase(report);
                        out.rebase_result(preview);
                    }
                    Action::Bisect(preview) => out.bisect(repo.apply_bisect(preview,cancel)?),
                    Action::HistoryIndex(change) => out.history_index(repo.change_history_index(*change, Some(progress), cancel)?, *change),
                    Action::BisectAuto { preview, progress, storage } => crate::bisect::automatic::outcome(&mut out, repo.run_bisect_auto(preview,storage,Some(progress),cancel)?),
                    Action::MailImport(preview) => out.mail_import(repo.apply_mail_import(preview,cancel)?,preview),
                    Action::Recovery(preview) => out.recovery(repo.apply_recovery(preview, cancel)?, preview),
                    Action::Tag(preview) => out.tag(repo.apply_tag(preview, cancel)?),
                    Action::RemoteTag(preview) => out.remote_tag(repo.apply_remote_tag(preview, cancel)?),
                    Action::TagBatch(review) => crate::batch::tag_batch_outcome(&mut out, repo.apply_tags(&review.ready, cancel)?),
                    Action::RemoteTagBatch(review) => crate::batch::remote_tag_batch_outcome(&mut out, repo.apply_remote_tags(&review.ready, cancel)?),
                    Action::AtomicPush(preview) => out.atomic_push(repo.apply_atomic_push_with_progress(preview, force_push, cancel)?, preview),
                    Action::Ignore(preview) => out.ignore(repo.apply_ignore(preview, cancel)?),
                    Action::Workflow{review,selected} => out=review.apply(&repo,selected,cancel)?,
                    Action::ForcePush(preview) => out.force_push(repo.apply_force_push_with_progress(preview, force_push, cancel)?, preview),
                    Action::Worktree(preview) => out.worktree(repo.apply_worktree(preview, cancel)?),
                    Action::Submodule(preview) => out.submodule(repo.apply_submodule(preview,cancel)?),
                    Action::SubmoduleAction(preview) => out.submodule_action(repo.apply_submodule_action(preview,cancel)?),
                    Action::Lfs(preview) => out.lfs(repo.apply_lfs_with_progress(preview,Some(progress),cancel)?, preview.action()),
                    Action::LfsLock(preview) => out.lfs_lock(repo.apply_lfs_lock(preview,cancel)?),
                    Action::FileEdit(preview) => out.file_edit(repo.apply_file_edit(preview, cancel)?),
                    Action::ApplyPatch(preview) => out.patch(repo.apply_patch_preview(preview,cancel)?, !preview.mode_changes().is_empty()),
                    Action::ExportPatch(preview) => {
                        repo.export_patch(preview,cancel)?;
                        out.command_succeeded=true;
                        out.summary=tr("Patch saved to a new file; existing files preserved.").into();
                        out.details.push(trf!("Patch file: {path}", path = preview.destination().display()));
                    },
                    Action::ExportPatchSeries(preview) => {
                        let report=repo.export_patch_series(preview,cancel)?;
                        out.command_succeeded=report.result.is_ok();
                        let folder=preview.destination().file_name().map_or_else(||preview.destination().display().to_string(),|n|n.to_string_lossy().into_owned());
                        let files = trn!(preview.entries().len(), "{n} patch file", "{n} patch files");
                        out.summary=match (report.published,out.command_succeeded) {
                            (true,true)=>trf!("{files} saved in {folder}", files, folder),
                            (true,false)=>trf!("{files} saved in {folder}, but checking them failed. Look at the folder before using it.", files, folder),
                            (false,_)=>tr("Commit series was not exported.").into(),
                        };
                        out.details.push(trf!(
                            "{result}: {path}. Working files and staging didn't change.",
                            result = if report.published { tr("Saved in") } else { tr("Nothing was saved in") },
                            path = preview.destination().display()
                        ));
                        if let Err(error)=report.result {out.details.push(user_error(&error));}
                        if let Some(folder)=report.retained {out.details.push(trf!("Preparation folder retained: {path}. It may be incomplete; inspect before removing it.", path = folder.display()));}
                    },
                    Action::SetSigning { expected, options } => {
                        let report = repo.set_signing(expected, options, cancel)?;
                        out.command(report.result);
                        if let Some(observed) = out.observe(tr("Reload signing settings"), report.observed) && out.command_succeeded {
                            if observed.local != *options { out.command_succeeded=false;out.details.push(tr("Observed local signing settings differ from the requested values. Reload before retrying.").into()); }
                            else { out.summary=tr("Repository-local signing settings saved").into();
                                if (options.format.is_some() && observed.effective.format != options.format) || (options.key.is_some() && observed.effective.key != options.key) || (options.sign_commits.is_some() && observed.effective.sign_commits != options.sign_commits) || (options.allowed_signers.is_some() && observed.effective.allowed_signers != options.allowed_signers) { out.details.push(tr("Another Git configuration overrides some saved local values. Reload signing settings to inspect effective values.").into()); }
                            }
                        }
                    },
                    Action::SetIdentity { expected, identity } => {
                        let report = repo.set_identity(expected, identity, cancel)?;
                        out.command(report.result);
                        if let Some(observed) = out.observe(tr("Reload repository identity"), report.identity)
                            && out.command_succeeded && ((identity.name.is_some() && observed.effective.name != identity.name)
                                || (identity.email.is_some() && observed.effective.email != identity.email)) {
                            out.details.push(tr("Local identity saved, but another Git configuration overrides it. Reopen Repository Settings to review the effective values.").into());
                        }
                        if out.command_succeeded { out.summary = tr("Repository-local identity saved; global Git settings unchanged").into(); }
                    }
                    Action::SetIssueLinks { expected, rules } => {
                        let report = repo.set_issue_links(expected, rules, cancel)?;
                        out.command(report.result);
                        if let Some(observed) = out.observe(tr("Reload issue link rules"), report.settings)
                            && out.command_succeeded
                        {
                            if observed.local != *rules {
                                out.command_succeeded = false;
                                out.details.push(tr("The saved rules differ from the requested ones. Reopen Repository Settings before retrying.").into());
                            } else {
                                out.summary = issue_link_summary(rules.len());
                            }
                        }
                    }
                    Action::CreateBranch(name) => out.branch(repo.create_branch(name, None, cancel)?),
                    Action::SwitchBranch(name) => out.branch(repo.switch_branch(name, cancel)?),
                    Action::CheckOutRemote { name, upstream } => {
                        out.branch(repo.check_out_remote_branch(name, upstream, cancel)?)
                    }
                    Action::UpdateSubmodules(root) => out = crate::general::update_submodules(&repo, root.as_deref(), cancel)?,
                    Action::RenameBranch(old, new) => out.branch(repo.rename_branch(old, new, cancel)?),
                    Action::DeleteBranch(name) => out.branch(repo.delete_branch(name, cancel)?),
                    Action::DeleteBranches(names) => crate::batch::branch_batch_outcome(&mut out, repo.delete_branches(names, cancel)?),
                    Action::RunCommand { name, program, arguments, storage } => crate::custom_commands::outcome(&mut out, name, repo.run_custom_command(program, arguments, storage, cancel)?),
                    Action::AddRemote { name, url } => out.remote(repo.add_remote(name, url, cancel)?),
                    Action::EditRemote { expected, kind, url } => out.remote(repo.set_remote_url(expected, *kind, url.as_deref(), cancel)?),
                    Action::RemoveRemote(expected) => out.remote(repo.remove_remote(expected, cancel)?),
                    Action::Stash {
                        message,
                        include_untracked,
                        paths,
                    } => out.stash(repo.push_stash_paths(
                        (!message.trim().is_empty()).then_some(message.as_str()),
                        *include_untracked,
                        paths,
                        cancel,
                    )?),
                    Action::ApplyStash { entry, restore_index } => {
                        out.stash(repo.apply_stash(&entry.id, *restore_index, cancel)?)
                    }
                    Action::DropStash(entry) => out.stash(repo.drop_stash(entry, cancel)?),
                    Action::Merge { target, mode } => out.merge(repo.merge(target, *mode, cancel)?),
                    Action::MergeReviewed(preview) => {
                        out.merge(repo.apply_merge(preview, cancel)?);
                        if preview.mode()==MergeMode::Squash && !out.command_succeeded {
                            out.details.push(tr("Squash does not create MERGE_HEAD. Resolve any conflicts in Changes, then create an ordinary commit. Use reviewed discard/restore to undo prepared files; Continue/Abort merge does not apply.").into());
                        }
                        if out.command_succeeded {match preview.mode(){
                            MergeMode::Squash=>{out.summary=tr("Squash prepared in Changes; no commit created. Review and commit it when ready.").into();out.recovery_pending=false;},
                            MergeMode::NoCommit=>out.summary=tr("Merge prepared without committing. Review Changes, then Continue or Abort merge.").into(),
                            _=>(),
                        }}
                    },
                    Action::ContinueMerge(message) => out.merge(repo.continue_merge(message, cancel)?),
                    Action::AbortMerge => out.merge(repo.abort_merge(cancel)?),
                    Action::FinishMerge => out.merge(repo.finish_committed_merge(cancel)?),
                    Action::GitFlowInit(preview) => crate::gitflow::init_outcome(&mut out, repo.apply_gitflow_init(preview, cancel)?),
                    Action::GitFlowStart(preview) => crate::gitflow::start_outcome(&mut out, preview, repo.apply_gitflow_start(preview, cancel)?),
                    Action::GitFlowFinish(preview) => crate::gitflow::finish_outcome(&mut out, preview, repo.apply_gitflow_finish(preview, cancel)?),
                    Action::Fetch(name) | Action::FetchWithTags(name,_) => {
                        let tags=if let Action::FetchWithTags(_,tags)=action{*tags}else{FetchTags::None};
                        let (result, status, branches) = if let Some(view) = network {
                            let (result, refreshed) = repo.fetch_with_refresh(
                                name, tags, Some(progress), cancel, |_| view.reconcile(self, root),
                            )?;
                            out.reconciled(refreshed);
                            (result, None, None)
                        } else {
                            let report = repo.fetch_with_tags(name, tags, Some(progress), cancel)?;
                            (report.result, report.status, Some(report.branches))
                        };
                        if let Some(fetch) = out.observe(tr("Fetch"), result) {
                            out.command_succeeded = true;
                            out.keep_output(fetch.output);
                            out.observe(tr("Interpret fetched refs"), fetch.updates);
                        }
                        if let Some(status) = status {
                            out.observe(tr("Refresh changes"), status);
                        }
                        if let Some(branches) = branches { out.observe(tr("Refresh branches"), branches); }
                    }
                    Action::PullFetch => {
                        let (fetch, prepared, observations) = if let Some(view) = network {
                            let report = repo.fetch_for_pull_with_refresh(
                                Some(progress), cancel, |_| view.reconcile(self, root),
                            )?;
                            out.reconciled(report.refreshed);
                            (report.fetch, report.prepared, None)
                        } else {
                            let report = repo.fetch_for_pull(Some(progress), cancel)?;
                            (report.fetch, report.prepared, Some((report.status, report.branches, report.state)))
                        };
                        if let Some(fetch) = out.observe(tr("Fetch upstream"), fetch) {
                            out.command_succeeded = true;
                            out.keep_output(fetch.output);
                            out.observe(tr("Interpret fetched refs"), fetch.updates);
                        }
                        if let Some(prepared) = prepared {
                            out.pull_fetched = out.observe(tr("Prepare fetched review"), prepared).map(Arc::new);
                        }
                        if let Some((status, branches, state)) = observations {
                            out.observe(tr("Refresh changes"), status);
                            out.observe(tr("Refresh branches"), branches);
                            out.observe(tr("Refresh operation"), state);
                        }
                        out.summary = if out.pull_fetched.is_some() {
                            tr("Upstream fetched. Review the integration before applying.")
                        } else {
                            tr("Pull review is unavailable. No integration was started; inspect the fetch result and refreshed state.")
                        }.into();
                    }
                    Action::PullReviewed(preview) => match repo.apply_pull(preview, cancel)? {
                        PullApplyReport::Merge(report) => out.merge(*report),
                        PullApplyReport::Rebase(report) => out.rebase(*report),
                    },
                    Action::Pull => {
                        let report = repo.pull_ff_only(Some(progress), cancel)?;
                        if let Some(fetch) = out.observe(tr("Fetch"), report.fetch) {
                            out.keep_output(fetch.output);
                            out.observe(tr("Interpret fetched refs"), fetch.updates);
                        }
                        if let Some(update) = report.update
                            && let Some(update) = out.observe(tr("Update branch"), update)
                        {
                            out.command_succeeded = true;
                            out.keep_output(update.output);
                            out.observe(tr("Verify branch tip"), update.verification);
                            if update.error_diagnostics {
                                out.details
                                    .push(tr("Git reported additional diagnostics after updating the branch.").into());
                            }
                        }
                        out.observe(tr("Refresh changes"), report.status);
                        out.observe(tr("Refresh branches"), report.branches);
                        out.observe(tr("Refresh operation"), report.state);
                    }
                    Action::Push {
                        remote,
                        local,
                        destination,
                        set_upstream,
                    } => {
                        let report = repo.push(
                            remote,
                            local,
                            destination,
                            PushOptions {
                                set_upstream: *set_upstream,
                            },
                            cancel,
                        )?;
                        out.summary = match report.remote_outcome {
                            PushRemoteOutcome::NotAttempted => tr("Push not attempted; no remote update was sent"),
                            PushRemoteOutcome::Confirmed => tr("Remote update confirmed"),
                            PushRemoteOutcome::Rejected => tr("Push rejected; remote branch was not updated by this push"),
                            PushRemoteOutcome::Unknown => tr("Remote outcome unknown; inspect the remote before retrying"),
                        }
                        .into();
                        out.command(report.result);
                        if let Some(update) = report.update {
                            out.observe(tr("Interpret remote result"), update);
                        }
                        if let Some(upstream) = report.upstream {
                            out.observe(tr("Verify upstream"), upstream);
                        }
                        if report.error_diagnostics {
                            out.details.push(
                                tr("Git reported additional diagnostics; local tracking/configuration may need attention.")
                                    .into(),
                            );
                        }
                        if let Some(status) = report.status {
                            out.observe(tr("Refresh changes"), status);
                        }
                        out.observe(tr("Refresh branches"), report.branches);
                    }
                }
                if out.summary.is_empty() {
                    // Activity shows this, so the operation is named in words, not by key.
                    let name = crate::operation_names::done(action.label());
                    out.summary = if out.command_succeeded {
                        trf!("{name} completed", name)
                    } else {
                        trf!(
                            "{name} did not complete; review the refreshed repository before retrying", name
                        )
                    };
                }
                Ok(out)
            },
        )
    }
    pub fn clone_repository(
        &self,
        source: CloneSource,
        destination: PathBuf,
        progress: &SyncSender<CloneProgress>,
        cancel: &CancellationToken,
    ) -> Result<Outcome> {
        self.request("clone", true, |git| {
            let report = git.clone_repository(&source, &destination, Some(progress), cancel)?;
            let mut out = Outcome::default();
            if let Some(output) = out.observe(tr("Clone"), report.command) {
                out.keep_output(output);
            }
            if let Some(verification) = report.verification {
                out.observe(tr("Verify clone"), verification);
            }
            let published = report
                .publication
                .is_some_and(|result| out.observe(tr("Publish destination"), result).is_some());
            if let Some(repo) = report.repository {
                out.observe(tr("Open repository"), repo);
            }
            if let Some(cleanup) = report.cleanup {
                out.observe(tr("Clean empty workspace"), cleanup);
            }
            if report.error_diagnostics {
                out.details
                    .push(tr("Git reported additional diagnostics during clone.").into());
            }
            out.command_succeeded = published;
            if published {
                out.open_repository = Some(destination);
                out.summary = tr("Clone published successfully").into();
            } else {
                out.retained_workspace = Some(report.staging_directory);
                out.summary =
                    tr("Clone was not published; existing destination files were preserved").into();
            }
            Ok(out)
        })
    }
}
/// Raw helper output stays behind an explicit local disclosure in the activity panel.
/// It is never copied into the GUI activity summary or the diagnostic log.
/// The result line of a saved Issue links page.
fn issue_link_summary(rules: usize) -> String {
    if rules == 0 {
        tr("Issue link rules removed from this repository's config; global Git settings unchanged").into()
    } else {
        trn!(
            rules,
            "{n} issue link rule saved in this repository's config; global Git settings unchanged",
            "{n} issue link rules saved in this repository's config; global Git settings unchanged"
        )
    }
}
/// "Paused at patch 2 of 4: conflict in 1 file."
fn paused_line(noun: &str, step: Option<&OperationStep>, conflicts: usize) -> String {
    let place = step.map_or_else(
        || tr("Paused").to_owned(),
        |s| trf!("Paused at {noun} {at} of {total}", noun, at = s.at, total = s.total),
    );
    match conflicts {
        0 => format!("{place}."),
        n => trn!(n, "{place}: conflict in {n} file.", "{place}: conflicts in {n} files.", place),
    }
}
fn paused_summary(noun: &str, report: &RebaseWriteReport) -> String {
    let conflicts = report.write.status.as_ref().map_or(0, |s| s.entries.iter().filter(|e| e.kind == EntryKind::Unmerged).count());
    paused_line(noun, report.state.as_ref().ok().and_then(|s| s.step.as_ref()), conflicts)
}
/// Like the Git layer's summary, this includes only fixed descriptions, never
/// matched content or file names. Both activity paths use the same translation.
pub(crate) fn secret_protection_summary(failure: &SecretProtectionFailure) -> String {
    let reason = match failure.code() {
        "ai_api_key_detected" => tr("a possible AI-provider API key"),
        "github_token_detected" => tr("a GitHub token"),
        "aws_access_key_detected" => tr("an AWS access key"),
        "private_key_detected" => tr("a private key"),
        "credential_detected" => tr("a possible hardcoded credential"),
        "environment_file_blocked" => tr("an environment file"),
        "secret_scan_incomplete" => tr("an incomplete safety check"),
        _ => return failure.summary(),
    };
    if failure.operation() == "push" {
        trf!("Push blocked: {reason}. Nothing was sent.", reason)
    } else {
        trf!("Commit blocked: {reason}. Nothing was committed.", reason)
    }
}

pub fn user_error(error: &Error) -> String {
    if let Some(failure) = error.signing_failure() {
        return trf!("Signing [{code}]: {reason}", code = failure.code(), reason = failure.guidance());
    }
    if let Error::Git {
        operation: "remote-add" | "remote-edit" | "remote-remove",
        stderr,
        ..
    } = error
        && String::from_utf8_lossy(stderr).contains("could not lock config file")
    {
        return tr("Remote configuration is locked or not writable. Check other Git operations and file permissions, then refresh before retrying. Rocket leaves existing lock files in place.").into();
    }
    if let Error::Git {
        operation, code, ..
    } = error
        && error.fetch_failure().is_none()
        && error.push_failure().is_none()
        && error.pull_failure().is_none()
        && error.clone_failure().is_none()
        && error.lfs_push_failure().is_none()
        && error.lfs_lock_failure().is_none()
    {
        return trf!(
            "Git {operation} failed (exit {code}). Review changes and the optional local Git output for details.",
            operation,
            code = code.map_or_else(|| tr("unknown").into(), |n| n.to_string())
        );
    }
    error.to_string()
}

#[cfg(test)]
mod remote_tag_report_tests {
    use super::*;
    fn output() -> Result<WriteOutput> {
        Ok(WriteOutput {
            stdout: Vec::new(),
            stderr: Vec::new(),
        })
    }
    #[test]
    fn translated_outcomes_preserve_command_ids_raw_output_and_recovery_state() {
        use crate::i18n::{Language, scoped};
        let step = OperationStep {
            at: 2,
            total: 7,
            kind: StepKind::Commit,
            subject: "PRIVATE".into(),
            branch: None,
        };
        assert_eq!(paused_line("patch", Some(&step), 1), "Paused at patch 2 of 7: conflict in 1 file.");
        for language in Language::ALL.into_iter().skip(1) {
            scoped(language, || {
                let mut out = Outcome::default();
                out.remote_tag(RemoteTagWriteReport {
                    result: Ok(WriteOutput {
                        stdout: b"Changes".to_vec(),
                        stderr: b"PRIVATE".to_vec(),
                    }),
                    observed: Ok(None),
                    verification: Ok(()),
                    error_diagnostics: true,
                });
                assert_eq!(Action::StageAll.label(), "stage");
                assert_eq!(out.raw_output, "ChangesPRIVATE");
                assert!(!out.command_succeeded && out.recovery_pending);
                assert!(!out.summary.contains("already matches"));
                assert!(!out.details.iter().any(|line| line.contains("Observed remote tag")));
                let paused = paused_line(tr("patch"), Some(&step), 3);
                assert!(!paused.contains("Paused") && !paused.contains("PRIVATE") && !paused.contains('{'));
                assert!(["2", "7", "3"].iter().all(|n| paused.contains(*n)), "{paused}");
            });
        }
    }

    #[test]
    fn remote_tag_unknown_state_does_not_claim_success() {
        let mut outcome = Outcome::default();
        outcome.remote_tag(RemoteTagWriteReport {
            result: output(),
            observed: Err(Error::Cancelled),
            verification: Err(Error::Tag(TagFailure::VerificationFailed)),
            error_diagnostics: false,
        });
        assert!(!outcome.command_succeeded && outcome.recovery_pending);
        assert!(
            outcome
                .details
                .iter()
                .any(|s| s.contains("Remote state is unknown"))
        );
    }
    #[test]
    fn remote_tag_cancelled_but_verified_reports_completed_remote_effect() {
        let mut outcome = Outcome::default();
        outcome.remote_tag(RemoteTagWriteReport {
            result: Err(Error::Cancelled),
            observed: Ok(None),
            verification: Ok(()),
            error_diagnostics: false,
        });
        assert!(!outcome.command_succeeded && outcome.recovery_pending);
        assert!(outcome.summary.contains("already matches"));
        assert!(outcome.details.iter().any(|s| s.contains("absent")));
    }
    #[test]
    fn remote_tag_error_diagnostics_require_review_even_with_zero_exit() {
        let mut outcome = Outcome::default();
        outcome.remote_tag(RemoteTagWriteReport {
            result: output(),
            observed: Ok(None),
            verification: Ok(()),
            error_diagnostics: true,
        });
        assert!(!outcome.command_succeeded && outcome.recovery_pending);
        assert!(outcome.summary.contains("already matches"));
        assert!(
            outcome
                .details
                .iter()
                .any(|s| s.contains("Git also reported an error"))
        );
    }
}

#[cfg(test)]
mod bisect_report_tests {
    use super::*;
    #[test]
    fn successful_command_with_failed_inspection_does_not_claim_restoration() {
        let mut outcome = Outcome::default();
        outcome.bisect(BisectWriteReport {
            result: Ok(WriteOutput {
                stdout: Vec::new(),
                stderr: Vec::new(),
            }),
            status: Err(Error::Cancelled),
            session: Err(Error::Cancelled),
            state: Err(Error::Cancelled),
            failure: None,
        });
        assert!(outcome.command_succeeded);
        assert!(outcome.recovery_pending);
        assert!(outcome.summary.contains("refresh was incomplete"));
        assert!(!outcome.summary.contains("restored"));
    }
}
