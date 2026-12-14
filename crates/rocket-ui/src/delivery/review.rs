//! The review of a new draft, a file, publishing or a workflow run in Rocket's review
//! dialog, as Re-run failed jobs has it: what will happen, then the action and how long
//! the review stays valid. × goes back to the form.
use super::view::{Widgets, file_size};
use super::*;
use crate::i18n::{trf, trn};

enum Choice {
    Confirm,
    Again,
    Close,
    Stop,
}

fn is_sha(s: &str) -> bool {
    s.len() == 40 && s.bytes().all(|b| b.is_ascii_hexdigit())
}

/// The dialog for the release review (`release`) or the workflow review, when it shows.
pub(super) fn show(ctx: &Context, state: &mut State, release: bool, subjects: &HashMap<String, String>, widgets: &mut Widgets) {
    let panel = if release { &state.release } else { &state.workflow };
    if !panel.dialog() {
        return;
    }
    let (Some((repo, session)), Some(request)) = (state.scope.clone(), panel.form.clone()) else { return };
    let preview = panel.preview.as_deref();
    let sending = panel.write.is_some();
    let checking = panel.read.is_some() || matches!(panel.next, Some(Command::Preview));
    let stopping = panel.stopping;
    let error = panel.error.clone();
    let live = state.live;
    let latest = state.latest_tag().map(str::to_owned);
    let account = session.login();
    let usual = trf!("{repository} · {host} · as {account}", repository = repo.path(), host = "GitHub", account);
    let tag_of = |id: u64| state.releases.iter().find(|r| r.id == id).map(|r| r.tag.clone()).unwrap_or_default();
    let (image, title, subtitle, action) = match &request {
        GitHubRequest::Create { tag, .. } => (Icon::Tag, trf!("Create draft {tag}", tag), usual, tr("Create draft")),
        GitHubRequest::Upload { release_id, file } => {
            let name = file.file_name().map(|n| n.to_string_lossy().into_owned()).unwrap_or_default();
            let subtitle = trf!("to draft {tag} · {repository} · as {account}", tag = tag_of(*release_id), repository = repo.path(), account);
            (Icon::File, trf!("Upload {name}", name), subtitle, tr("Upload"))
        }
        GitHubRequest::Publish { release_id, .. } => (Icon::Tag, trf!("Publish {tag}", tag = tag_of(*release_id)), usual, tr("Publish release")),
        GitHubRequest::Run { .. } => (Icon::Play, tr("Run workflow").to_owned(), usual, tr("Run workflow")),
    };
    let head = pages::ReviewHeader { image, title: &title, subtitle: &subtitle, danger: false };
    let mut choice = None;
    let response = pages::review_at(ctx, "delivery-review", 560.0, head, widgets, "delivery-scroll", !sending, |ui, part, widgets| match part {
        pages::Part::Body => {
            ui.spacing_mut().item_spacing.y = 10.0;
            if let Some(error) = &error {
                let shown = ui.scope(|ui| pages::callout(ui, RED(), error)).response.rect;
                pages::region(widgets, "delivery-error", shown.intersect(ui.clip_rect()), true);
            }
            match preview {
                Some(p) => body(ui, p, &repo, subjects, latest.as_deref()),
                None if checking => pages::busy_line(ui, tr("Checking with GitHub")),
                None => {}
            }
        }
        pages::Part::Footer => {
            if sending {
                let r = pages::ghost(ui, !stopping, if stopping { tr("Stopping") } else { tr("Stop") });
                control(widgets, "delivery-stop", &r, ui.clip_rect());
                if r.clicked() {
                    choice = Some(Choice::Stop);
                }
                ui.spinner();
                ui.label(RichText::new(tr("Sending the request")).color(MUTED()));
                return;
            }
            let left = preview.map(GitHubPreview::remaining);
            let expired = left.is_some_and(|d| d.is_zero());
            if expired || (preview.is_none() && error.is_some() && !checking) {
                let r = pages::primary(ui, live, tr("Review again"));
                control(widgets, "delivery-preview", &r, ui.clip_rect());
                if r.clicked() {
                    choice = Some(Choice::Again);
                }
            } else {
                let r = pages::primary(ui, live && preview.is_some() && error.is_none(), action);
                control(widgets, "delivery-confirm", &r, ui.clip_rect());
                if r.clicked() {
                    choice = Some(Choice::Confirm);
                }
            }
            if let Some(left) = left {
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    ui.spacing_mut().item_spacing.x = 6.0;
                    let (mark, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
                    icon(ui.painter(), mark, Icon::Clock, HINT());
                    let words = if left.is_zero() {
                        tr("This review expired").to_owned()
                    } else {
                        let s = left.as_secs();
                        trf!("Valid for {time}", time = format!("{}:{:02}", s / 60, s % 60))
                    };
                    ui.label(RichText::new(words).size(12.5).color(HINT()));
                });
                ctx.request_repaint_after(Duration::from_millis(250));
            }
        }
    });
    if choice.is_none() && response.should_close() && !sending {
        choice = Some(Choice::Close);
    }
    let panel = if release { &mut state.release } else { &mut state.workflow };
    match choice {
        Some(Choice::Confirm) => {
            // A file's upload shows in its row: name and size from the review.
            if let Some(GitHubChange::Upload { draft, file }) = panel.preview.as_ref().map(|p| &p.plan().change) {
                state.uploading = Some((draft.id, file.name.clone(), file.size));
            }
            panel.ask(ctx, Command::Confirm);
        }
        Some(Choice::Again) => panel.ask(ctx, Command::Preview),
        Some(Choice::Close) => {
            panel.close_review();
            // A release's request is rebuilt from its form or its button.
            if release {
                panel.form = None;
            }
        }
        Some(Choice::Stop) => {
            if let Some(task) = &panel.write {
                task.cancel();
                panel.stopping = true;
            }
        }
        None => {}
    }
}

/// Rows of a review card: the label in a fixed column, a hairline between rows.
struct Rows<'a> {
    ui: &'a mut Ui,
    width: f32,
    first: bool,
}

impl Rows<'_> {
    fn row(&mut self, key: &str, value: impl FnOnce(&mut Ui)) {
        if !self.first {
            let y = self.ui.cursor().top();
            self.ui.painter().hline(self.ui.max_rect().x_range(), y, Stroke::new(1.0, CARD_LINE()));
        }
        self.first = false;
        let width = self.width;
        Frame::new().inner_margin(Margin::symmetric(12, 8)).show(self.ui, |ui| {
            ui.set_width(ui.available_width());
            pages::key_value(ui, key, width, value);
        });
    }
}

/// A card whose labels are `keys`, measured so a translated label fits its column.
fn card(ui: &mut Ui, keys: &[&str], content: impl FnOnce(&mut Rows)) {
    let width = keys
        .iter()
        .map(|k| ui.painter().layout_no_wrap((*k).to_owned(), FontId::proportional(13.0), HINT()).size().x)
        .fold(0.0, f32::max)
        .clamp(72.0, 150.0)
        + 4.0;
    Frame::new().fill(CARD()).stroke(Stroke::new(1.0, CARD_STROKE())).corner_radius(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        content(&mut Rows { ui, width, first: true });
    });
}

fn text(ui: &mut Ui, value: &str) {
    ui.add(Label::new(RichText::new(value).size(13.0)).wrap());
}

fn mono(ui: &mut Ui, value: &str) {
    ui.add(Label::new(RichText::new(value).monospace().size(12.0)).wrap());
}

fn hint(ui: &mut Ui, value: &str) {
    ui.add(Label::new(RichText::new(value).size(12.0).color(HINT())).wrap());
}

/// A line under the cards, with its mark.
fn note(ui: &mut Ui, mark: Icon, words: &str) {
    ui.horizontal_top(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (rect, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
        icon(ui.painter(), Rect::from_center_size(rect.center(), vec2(13.0, 13.0)), mark, HINT());
        ui.add(Label::new(RichText::new(words).size(12.5).color(HINT())).wrap());
    });
}

fn yes(value: bool) -> &'static str {
    if value { tr("Yes") } else { tr("No") }
}

/// The tag and what publishing does to it.
fn tag_value(ui: &mut Ui, tag: &str, plan: &GitHubPlan, publishing: bool) {
    ui.horizontal_wrapped(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        ui.label(RichText::new(tag).monospace().size(12.0));
        let short = &plan.commit[..7.min(plan.commit.len())];
        let words = match (plan.tag_exists, publishing) {
            (true, _) => trf!("exists at {commit}", commit = short),
            (false, false) => tr("new: GitHub creates it when you publish").to_owned(),
            (false, true) => trf!("new, created at {commit} when you publish", commit = short),
        };
        ui.label(RichText::new(words).size(12.5).color(HINT()));
    });
}

/// The commit, then its subject from history and the branch it came from.
fn commit_value(ui: &mut Ui, commit: &str, subjects: &HashMap<String, String>, branch: Option<&str>) {
    mono(ui, commit);
    let mut parts = Vec::new();
    if let Some(subject) = subjects.get(commit) {
        parts.push(subject.clone());
    }
    if let Some(branch) = branch {
        parts.push(trf!("{branch} on GitHub", branch));
    }
    if !parts.is_empty() {
        hint(ui, &parts.join(" · "));
    }
}

fn notes_value(ui: &mut Ui, body: &str) {
    if body.trim().is_empty() {
        hint(ui, tr("No release notes."));
    } else {
        notes::show(ui, body, 12.5);
    }
}

fn body(ui: &mut Ui, p: &GitHubPreview, repo: &ForgeRepository, subjects: &HashMap<String, String>, latest: Option<&str>) {
    let plan = p.plan();
    let visibility = if plan.private { tr("Private") } else { tr("Public") };
    match (&plan.change, p.request()) {
        (GitHubChange::Create, GitHubRequest::Create { tag, target, title, notes, prerelease }) => {
            let keys = [tr("Repository"), tr("Tag"), tr("Commit"), tr("Title"), tr("Pre-release"), tr("Release notes")];
            card(ui, &keys, |rows| {
                rows.row(keys[0], |ui| text(ui, &format!("{} · {visibility}", repo.path())));
                rows.row(keys[1], |ui| tag_value(ui, tag, plan, false));
                rows.row(keys[2], |ui| commit_value(ui, &plan.commit, subjects, (!is_sha(target)).then_some(target.as_str())));
                rows.row(keys[3], |ui| text(ui, title));
                rows.row(keys[4], |ui| text(ui, yes(*prerelease)));
                rows.row(keys[5], |ui| notes_value(ui, notes));
            });
            note(ui, Icon::Info, tr("Only people with push access see a draft. Nothing is public until you publish it."));
        }
        (GitHubChange::Upload { draft, file }, GitHubRequest::Upload { file: path, .. }) => {
            let keys = [tr("File"), tr("From"), "SHA-256", tr("Draft")];
            card(ui, &keys, |rows| {
                rows.row(keys[0], |ui| text(ui, &format!("{} · {}", file.name, file_size(file.size))));
                rows.row(keys[1], |ui| {
                    let folder = path.parent().map(crate::views::display_path).unwrap_or_default();
                    text(ui, &folder);
                });
                rows.row(keys[2], |ui| mono(ui, &file.sha256));
                rows.row(keys[3], |ui| {
                    let files = trn!(draft.assets.len(), "{n} file", "{n} files");
                    let words = if draft.title.is_empty() { format!("{} · {files}", draft.tag) } else { format!("{} · {} · {files}", draft.tag, draft.title) };
                    text(ui, &words);
                });
            });
            note(ui, Icon::Info, tr("After the upload, Rocket checks GitHub's SHA-256 against this one."));
        }
        (GitHubChange::Publish { draft }, GitHubRequest::Publish { latest: make_latest, .. }) => {
            if !plan.private {
                pages::callout(ui, AMBER(), &trf!("{repository} is public: anyone can see this release and its files.", repository = repo.path()));
            }
            let keys = [tr("Tag"), tr("Title"), tr("Latest"), tr("Pre-release")];
            card(ui, &keys, |rows| {
                rows.row(keys[0], |ui| tag_value(ui, &draft.tag, plan, true));
                rows.row(keys[1], |ui| text(ui, if draft.title.is_empty() { &draft.tag } else { &draft.title }));
                rows.row(keys[2], |ui| match latest.filter(|t| *make_latest && *t != draft.tag) {
                    Some(previous) => text(ui, &format!("{} · {}", yes(true), trf!("replaces {tag}", tag = previous))),
                    None => text(ui, yes(*make_latest)),
                });
                rows.row(keys[3], |ui| text(ui, yes(draft.prerelease)));
            });
            pages::titled_card(
                ui,
                |ui| {
                    ui.label(RichText::new(tr("Files")).font(semibold(13.0)));
                    ui.label(RichText::new(draft.assets.len().to_string()).size(12.5).color(HINT()));
                },
                |ui| {
                    if draft.assets.is_empty() {
                        hint(ui, tr("No files."));
                    }
                    for asset in &draft.assets {
                        ui.vertical(|ui| {
                            ui.spacing_mut().item_spacing.y = 1.0;
                            ui.horizontal(|ui| {
                                let (mark, _) = ui.allocate_exact_size(vec2(14.0, 16.0), Sense::hover());
                                icon(ui.painter(), Rect::from_center_size(mark.center(), vec2(12.0, 12.0)), Icon::File, HINT());
                                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                                    ui.label(RichText::new(file_size(asset.file.size)).size(12.5).color(MUTED()));
                                    ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                        ui.add(Label::new(RichText::new(&asset.file.name).size(13.0)).truncate());
                                    });
                                });
                            });
                            ui.horizontal(|ui| {
                                ui.add_space(22.0);
                                ui.add(Label::new(RichText::new(&asset.file.sha256).monospace().size(11.0).color(HINT())).wrap());
                            });
                        });
                    }
                },
            );
            pages::titled_card(
                ui,
                |ui| {
                    ui.label(RichText::new(tr("Release notes")).font(semibold(13.0)));
                },
                |ui| notes_value(ui, &draft.notes),
            );
            if plan.private {
                note(ui, Icon::Info, &trf!("People who can read {repository} can see this release and its files.", repository = repo.path()));
            }
        }
        (GitHubChange::Run { path, .. }, GitHubRequest::Run { reference, inputs, .. }) => {
            let keys = [tr("Repository"), tr("Workflow"), tr("Branch or tag"), tr("Commit"), tr("Inputs")];
            card(ui, &keys, |rows| {
                rows.row(keys[0], |ui| text(ui, &format!("{} · {visibility}", repo.path())));
                rows.row(keys[1], |ui| mono(ui, path));
                rows.row(keys[2], |ui| mono(ui, reference));
                rows.row(keys[3], |ui| commit_value(ui, &plan.commit, subjects, None));
                rows.row(keys[4], |ui| {
                    if inputs.is_empty() {
                        hint(ui, "—");
                    }
                    for (key, value) in inputs {
                        mono(ui, &format!("{key}={value}"));
                    }
                });
            });
        }
        _ => {}
    }
}
