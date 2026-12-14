//! The New draft form in the details pane, and Actions' Run workflow form in the same look.
use super::view::{Widgets, button};
use super::*;
use crate::i18n::{trf, trn};
use std::collections::HashSet;

/// What the repository itself knows for the page, read before the page borrows its state.
#[derive(Default)]
pub(super) struct Local {
    /// The branches GitHub has, as this repository last fetched them.
    pub branches: Vec<GitHubBranch>,
    /// The branch a new draft starts from: the current one, else GitHub's default.
    pub default: Option<String>,
    /// Subjects of the commits the page names, from loaded history, by full id.
    pub subjects: HashMap<String, String>,
    /// owner/name of the GitHub.com repository a remote names.
    pub github_path: Option<String>,
}

pub(super) struct GitHubBranch {
    pub name: String,
    pub commit: String,
    /// Commits the local branch that tracks it has and GitHub doesn't.
    pub ahead: u32,
    /// The tracking branch is checked out.
    pub current: bool,
}

impl Local {
    pub(super) fn read(tab: &Tab) -> Self {
        let state = &tab.delivery;
        let Some(snapshot) = &tab.snapshot else { return Self::default() };
        let mut github_path = None;
        let remotes: Vec<&[u8]> = snapshot
            .remotes
            .iter()
            .filter(|remote| {
                remote.urls.iter().any(|url| {
                    let Some(found) = ForgeRepository::from_known_remote(url).filter(|f| f.config().provider() == ForgeProvider::GitHub) else {
                        return false;
                    };
                    let ours = state.scope.as_ref().is_none_or(|(repo, _)| found.path().eq_ignore_ascii_case(repo.path()));
                    if ours && github_path.is_none() {
                        github_path = Some(found.path().to_owned());
                    }
                    ours
                })
            })
            .map(|remote| remote.name.as_slice())
            .collect();
        let mut branches = Vec::new();
        let mut remote_head = None;
        // Each local branch by the remote branch it tracks: one pass, then look-ups.
        let tracking: HashMap<&[u8], &Branch> = snapshot
            .branches
            .iter()
            .filter(|l| l.kind == BranchKind::Local)
            .filter_map(|l| Some((l.upstream.as_deref()?, l)))
            .collect();
        for b in snapshot.branches.iter().filter(|b| b.kind == BranchKind::Remote) {
            let Some(rest) = b.reference.strip_prefix(b"refs/remotes/") else { continue };
            let Some(remote) = remotes.iter().find(|r| rest.starts_with(r) && rest.get(r.len()) == Some(&b'/')) else { continue };
            let name = &rest[remote.len() + 1..];
            if let Some(target) = &b.symbolic_target {
                // origin/HEAD names GitHub's default branch.
                remote_head = target.strip_prefix(b"refs/remotes/").and_then(|t| t.strip_prefix(*remote)).and_then(|t| t.strip_prefix(b"/")).map(|t| String::from_utf8_lossy(t).into_owned());
                continue;
            }
            if name == b"HEAD" {
                continue;
            }
            let local = tracking.get(b.reference.as_slice());
            branches.push(GitHubBranch {
                name: String::from_utf8_lossy(name).into_owned(),
                commit: b.target.as_str().to_owned(),
                ahead: local.and_then(|l| l.ahead_behind).map_or(0, |(ahead, _)| ahead),
                current: local.is_some_and(|l| l.is_head),
            });
        }
        let default = branches
            .iter()
            .find(|b| b.current)
            .map(|b| b.name.clone())
            .or(remote_head)
            .or_else(|| branches.first().map(|b| b.name.clone()));
        let wanted: HashSet<String> = branches
            .iter()
            .map(|b| b.commit.clone())
            .chain(state.releases.iter().map(|r| r.target.to_ascii_lowercase()).filter(|t| t.len() == 40))
            .collect();
        let subjects = tab
            .loaded_commits()
            .iter()
            .filter(|c| wanted.contains(c.id.as_str()))
            .map(|c| (c.id.as_str().to_owned(), c.subject_lossy().into_owned()))
            .collect();
        Self { branches, default, subjects, github_path }
    }
}

/// A field's label above it.
fn label(ui: &mut Ui, text: &str) -> Response {
    ui.label(RichText::new(text).size(12.5).color(MUTED()))
}

fn line(ui: &mut Ui, widgets: &mut Widgets, id: &str, caption: &str, text: &mut String) {
    let caption = label(ui, caption);
    let r = ui.add(TextEdit::singleline(text).id_salt(id).desired_width(f32::INFINITY)).labelled_by(caption.id);
    control(widgets, id, &r, ui.clip_rect());
}

/// The form's foot: what Review does, then Cancel and Review. Returns (cancel, review).
fn footer(ui: &mut Ui, widgets: &mut Widgets, hint: &str, why: Option<&str>, enabled: bool) -> (bool, bool) {
    let top = ui.cursor().top();
    ui.painter().hline(ui.max_rect().x_range(), top, Stroke::new(1.0, CARD_LINE()));
    ui.add_space(10.0);
    ui.horizontal(|ui| {
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            let review = pages::primary(ui, enabled && why.is_none(), tr("Review"));
            let review = match why {
                Some(why) => review.on_disabled_hover_text(why),
                None => review,
            };
            control(widgets, "delivery-preview", &review, ui.clip_rect());
            let cancel = button(ui, widgets, "delivery-cancel", tr("Cancel"), false, true);
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                ui.add(Label::new(RichText::new(hint).size(12.0).color(HINT())).wrap());
            });
            (cancel, review.clicked())
        })
        .inner
    })
    .inner
}

/// Two columns side by side, the first `share` of the width.
fn columns(
    ui: &mut Ui,
    share: f32,
    widgets: &mut Widgets,
    first: impl FnOnce(&mut Ui, &mut Widgets),
    second: impl FnOnce(&mut Ui, &mut Widgets),
) {
    let width = ui.available_width();
    let gap = 14.0;
    let left = ((width - gap) * share).floor();
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = gap;
        ui.allocate_ui_with_layout(vec2(left, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(left);
            ui.spacing_mut().item_spacing.y = 4.0;
            first(ui, widgets);
        });
        ui.allocate_ui_with_layout(vec2(width - gap - left, 0.0), Layout::top_down(Align::Min), |ui| {
            ui.set_width(width - gap - left);
            ui.spacing_mut().item_spacing.y = 4.0;
            second(ui, widgets);
        });
    });
}

/// The New draft form in the details pane. The list beside it stays.
pub(super) fn draft(ui: &mut Ui, state: &mut State, local: &Local, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    let latest = state.latest_tag().map(str::to_owned);
    let used: HashSet<String> = state.releases.iter().map(|r| r.tag.clone()).collect();
    let live = state.live;
    let generating = state.generate.is_some() || state.generate_want;
    let ready = !state.release.busy() && !state.release.reviewing;
    let Some(draft) = state.draft.as_mut() else { return };
    let tag = draft.tag.trim().to_owned();
    let why = if tag.is_empty() {
        Some(tr("Enter a tag"))
    } else if used.contains(&tag) {
        Some(tr("A release already uses this tag"))
    } else if draft.target.is_empty() {
        Some(tr("Choose a target branch"))
    } else if draft.title.trim().is_empty() {
        Some(tr("Enter a title"))
    } else {
        None
    };
    let mut generate = false;
    let mut push = false;
    let foot = 52.0;
    let area = ScrollArea::vertical()
        .id_salt("delivery-new-draft")
        .max_height((ui.available_height() - foot).max(60.0))
        .auto_shrink([false, false])
        .show(ui, |ui| {
            // Room for the scroll bar, which floats over the content's right edge.
            ui.set_width(ui.available_width() - 10.0);
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(tr("New draft")).font(semibold(16.0)));
            ui.label(RichText::new(tr("GitHub keeps it as a draft until you publish it.")).size(12.5).color(HINT()));
            ui.add_space(4.0);
            columns(
                ui,
                0.38,
                widgets,
                |ui, widgets| {
                    line(ui, widgets, "delivery-tag", tr("Tag"), &mut draft.tag);
                    if used.contains(draft.tag.trim()) {
                        ui.label(RichText::new(trf!("A release already uses {tag}", tag = draft.tag.trim())).size(12.0).color(RED()));
                    } else if let Some(latest) = &latest {
                        ui.label(RichText::new(trf!("Latest release: {tag}", tag = latest)).size(12.0).color(HINT()));
                    }
                },
                |ui, widgets| {
                    let caption = label(ui, tr("Target"));
                    if local.branches.is_empty() {
                        // History has no GitHub branch yet: GitHub checks the name typed.
                        let r = ui.add(TextEdit::singleline(&mut draft.target).id_salt("delivery-target").desired_width(f32::INFINITY)).labelled_by(caption.id);
                        control(widgets, "delivery-target", &r, ui.clip_rect());
                    } else {
                        let shown = if draft.target.is_empty() { tr("Choose a branch") } else { draft.target.as_str() };
                        let combo = ComboBox::from_id_salt("delivery-target").width(ui.available_width()).selected_text(shown).show_ui(ui, |ui| {
                            for (i, b) in local.branches.iter().enumerate() {
                                let r = ui.selectable_value(&mut draft.target, b.name.clone(), &b.name);
                                control(widgets, format!("delivery-target-{i}"), &r, ui.clip_rect());
                            }
                        });
                        control(widgets, "delivery-target", &combo.response, ui.clip_rect());
                    }
                    if let Some(b) = local.branches.iter().find(|b| b.name == draft.target) {
                        ui.horizontal(|ui| {
                            ui.spacing_mut().item_spacing.x = 6.0;
                            ui.label(RichText::new(tr("On GitHub:")).size(12.0).color(HINT()));
                            ui.label(RichText::new(&b.commit[..7]).monospace().size(11.5).color(MUTED()));
                            if let Some(subject) = local.subjects.get(&b.commit) {
                                ui.add(Label::new(RichText::new(subject).size(12.0).color(HINT())).truncate());
                            }
                        });
                    }
                },
            );
            if let Some(b) = local.branches.iter().find(|b| b.name == draft.target && b.ahead > 0) {
                let text = trn!(
                    b.ahead,
                    "{n} commit on this branch isn't on GitHub yet. The draft will use GitHub's {commit}.",
                    "{n} commits on this branch aren't on GitHub yet. The draft will use GitHub's {commit}.",
                    commit = &b.commit[..7]
                );
                if let Some(r) = pages::notice_strip(ui, AMBER(), &text, b.current.then_some(tr("Push"))) {
                    control(widgets, "delivery-push", &r, ui.clip_rect());
                    push = r.clicked();
                }
            }
            line(ui, widgets, "delivery-title", tr("Title"), &mut draft.title);
            ui.horizontal(|ui| {
                label(ui, tr("Release notes"));
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let r = pages::segments(ui, &[(tr("Write"), !state.notes_preview), (tr("Preview"), state.notes_preview)]);
                    control(widgets, "delivery-notes-write", &r[0], ui.clip_rect());
                    control(widgets, "delivery-notes-preview", &r[1], ui.clip_rect());
                    if r[0].clicked() {
                        state.notes_preview = false;
                    }
                    if r[1].clicked() {
                        state.notes_preview = true;
                    }
                    if generating {
                        ui.spinner();
                    } else {
                        let can = live && !draft.tag.trim().is_empty() && !draft.target.is_empty();
                        let g = pages::tool(ui, Icon::Sparkle, tr("Generate from changes"), can);
                        let g = g.on_hover_text(tr("GitHub writes notes from the pull requests merged since the last release. Nothing is saved."));
                        control(widgets, "delivery-generate", &g, ui.clip_rect());
                        generate = g.clicked();
                    }
                });
            });
            if state.notes_preview {
                Frame::new()
                    .fill(PANEL())
                    .stroke(Stroke::new(1.0, BORDER()))
                    .corner_radius(6)
                    .inner_margin(Margin::symmetric(10, 8))
                    .show(ui, |ui| {
                        ui.set_width(ui.available_width());
                        ui.set_min_height(150.0);
                        if draft.notes.trim().is_empty() {
                            ui.label(RichText::new(tr("No release notes.")).size(12.5).color(HINT()));
                        } else {
                            notes::show(ui, &draft.notes, 12.5);
                        }
                    });
            } else {
                let r = ui.add(TextEdit::multiline(&mut draft.notes).id_salt("delivery-notes").desired_rows(8).desired_width(f32::INFINITY));
                control(widgets, "delivery-notes", &r, ui.clip_rect());
            }
            if let Some(error) = &state.generate_error {
                ui.add(Label::new(RichText::new(error).size(12.0).color(RED())).wrap());
            }
            ui.horizontal(|ui| {
                let r = ui.checkbox(&mut draft.prerelease, tr("Pre-release"));
                control(widgets, "delivery-prerelease", &r, ui.clip_rect());
                ui.label(RichText::new(tr("not ready for production, so never the latest release")).size(12.0).color(HINT()));
            });
        });
    pages::region(widgets, "delivery-scroll", area.inner_rect.intersect(ui.clip_rect()), true);
    let (cancel, review) = footer(
        ui,
        widgets,
        tr("Review checks the tag and the commit on GitHub. Nothing is saved before Create draft."),
        why,
        live && ready,
    );
    if generate {
        state.generate_want = true;
        state.generate_error = None;
    }
    if push {
        intents.push(Intent::Dialog(crate::app::DialogKind::Push));
    }
    if cancel {
        state.draft = None;
        state.drafting = false;
        state.generate = None;
        state.generate_want = false;
        state.generate_error = None;
        state.generated = None;
        state.focused = false;
    }
    if review && let Some(draft) = &state.draft {
        state.release.edit(draft.request());
        state.release.ask(ui.ctx(), Command::Preview);
    }
}

/// Actions → Run workflow, in the same look as New draft.
pub(super) fn workflow(ui: &mut Ui, state: &mut State, widgets: &mut Widgets) {
    let panel = &mut state.workflow;
    let ready = !panel.busy() && !panel.reviewing;
    let reading = panel.read.is_some() && !panel.reviewing;
    let error = panel.error.clone().filter(|_| !panel.reviewing);
    let Some(GitHubRequest::Run { workflow, reference, .. }) = panel.form.as_mut() else { return };
    let why = if workflow.is_empty() {
        Some(tr("Choose a workflow"))
    } else if reference.trim().is_empty() {
        Some(tr("Enter a branch or tag"))
    } else {
        None
    };
    let workflows = &state.workflows;
    let inputs = &mut state.inputs;
    let mut refresh = false;
    let (cancel, review) = Frame::new()
        .fill(VIEW_BG())
        .stroke(Stroke::new(1.0, CARD_STROKE()))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(18, 14))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.label(RichText::new(tr("Run workflow")).font(semibold(16.0)));
            ui.label(RichText::new(tr("Choose a workflow with workflow_dispatch. Do not enter secrets.")).size(12.5).color(HINT()));
            ui.add_space(4.0);
            columns(
                ui,
                0.6,
                widgets,
                |ui, widgets| {
                    label(ui, tr("Workflow"));
                    let name = workflows
                        .iter()
                        .find(|w| w.id.to_string() == *workflow)
                        .map(|w| w.path.as_str())
                        .unwrap_or(tr("Choose a workflow"));
                    let dropdown = ComboBox::from_id_salt("delivery-workflows").width(ui.available_width()).selected_text(name).show_ui(ui, |ui| {
                        for w in workflows {
                            let r = ui.selectable_value(&mut *workflow, w.id.to_string(), format!("{} · {}", w.name, w.path));
                            control(widgets, format!("delivery-workflow-{}", w.id), &r, ui.clip_rect());
                        }
                    });
                    control(widgets, "delivery-workflows", &dropdown.response, ui.clip_rect());
                    if reading {
                        pages::busy_line(ui, tr("Reading workflows"));
                    } else if workflows.is_empty() {
                        ui.horizontal(|ui| {
                            if error.is_none() {
                                ui.label(RichText::new(tr("No active workflows found.")).size(12.0).color(HINT()));
                            }
                            refresh = button(ui, widgets, "delivery-retry", tr("Refresh"), false, true);
                        });
                    }
                },
                |ui, widgets| line(ui, widgets, "delivery-ref", tr("Branch or tag"), reference),
            );
            let caption = label(ui, tr("Inputs (one NAME=value per line)"));
            let r = ui
                .add(TextEdit::multiline(inputs).id_salt("delivery-inputs").desired_rows(4).desired_width(f32::INFINITY))
                .labelled_by(caption.id);
            control(widgets, "delivery-inputs", &r, ui.clip_rect());
            if let Some(error) = &error {
                ui.add(Label::new(RichText::new(error).size(12.0).color(RED())).wrap());
            }
            ui.add_space(4.0);
            footer(
                ui,
                widgets,
                tr("Review checks the workflow and the commit on GitHub. Nothing runs before Run workflow."),
                why,
                ready,
            )
        })
        .inner;
    let panel = &mut state.workflow;
    if cancel {
        *panel = Panel::default();
    } else if review {
        panel.ask(ui.ctx(), Command::Preview);
    }
    if refresh {
        panel.next = Some(Command::Workflows);
        panel.error = None;
        ui.ctx().request_repaint();
    }
}
