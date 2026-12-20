use super::*;
use crate::actions::Reach;
use crate::i18n::{trf, trn};

pub(super) type Widgets = HashMap<String, UiControl>;

/// Below this page width the list and a release take turns, as on Actions.
const COMPACT: f32 = 850.0;

pub(super) fn button(ui: &mut Ui, widgets: &mut Widgets, id: &str, label: &str, primary: bool, enabled: bool) -> bool {
    let r = if primary {
        pages::primary(ui, enabled, label)
    } else {
        pages::ghost(ui, enabled, label)
    };
    control(widgets, id, &r, ui.clip_rect());
    r.clicked()
}

/// "6 B", "41 KB" or "41 MB".
pub(super) fn file_size(bytes: u64) -> String {
    if bytes < 1024 {
        format!("{bytes} B")
    } else {
        crate::explore::size(bytes)
    }
}

/// The first 8 and last 4 characters of a SHA-256, as GitHub's lists show it.
fn short_hash(sha: &str) -> String {
    if sha.len() > 12 {
        format!("{}…{}", &sha[..8], &sha[sha.len() - 4..])
    } else {
        sha.to_owned()
    }
}

/// The release's page: GitHub's own link, else one from its tag, else the Releases page.
fn release_link(repo: &ForgeRepository, r: &GitHubRelease) -> String {
    r.link.clone().unwrap_or_else(|| if r.draft { repo.releases_url() } else { repo.release_url(&r.tag) })
}

/// The mark a release's row and card show: its state's colour.
fn tint(r: &GitHubRelease, latest: bool) -> Color32 {
    if r.draft {
        AMBER()
    } else if latest {
        GREEN()
    } else if r.prerelease {
        VIOLET()
    } else {
        FAINT()
    }
}

/// The pill after a release's name: Draft, Latest or Pre-release.
fn pill(r: &GitHubRelease, latest: bool) -> Option<(&'static str, Color32)> {
    if r.draft {
        Some((tr("Draft"), AMBER()))
    } else if latest {
        Some((tr("Latest"), GREEN()))
    } else if r.prerelease {
        Some((tr("Pre-release"), VIOLET()))
    } else {
        None
    }
}

fn paint_pill(painter: &Painter, right: Pos2, text: &str, color: Color32) -> Rect {
    let galley = painter.layout_no_wrap(text.to_owned(), semibold(11.0), color);
    let rect = Rect::from_min_max(pos2(right.x - galley.size().x - 16.0, right.y - 10.0), pos2(right.x, right.y + 10.0));
    painter.rect_filled(rect, 10.0, color.gamma_multiply(0.14));
    painter.galley(pos2(rect.left() + 8.0, rect.center().y - galley.size().y / 2.0), galley, color);
    rect
}

fn pill_widget(ui: &mut Ui, text: &str, color: Color32) {
    let galley = ui.painter().layout_no_wrap(text.to_owned(), semibold(11.0), color);
    let (rect, _) = ui.allocate_exact_size(vec2(galley.size().x + 16.0, 20.0), Sense::hover());
    paint_pill(ui.painter(), pos2(rect.right(), rect.center().y), text, color);
}

/// "3 files · 1284 downloads" or, for a draft, "2 files · by mchen".
fn row_detail(r: &GitHubRelease) -> String {
    let files = trn!(r.assets.len(), "{n} file", "{n} files");
    if r.assets.is_empty() && !r.draft {
        return files;
    }
    if r.draft {
        return match &r.author {
            Some(account) => format!("{files} · {}", trf!("by {account}", account)),
            None => files,
        };
    }
    let downloads: u64 = r.assets.iter().map(|a| a.downloads).sum();
    format!("{files} · {}", trn!(downloads, "{n} download", "{n} downloads"))
}

/// When a draft was created, or a release published.
fn row_when(r: &GitHubRelease, now: u64) -> String {
    match (r.draft, r.published.or(r.created)) {
        (true, _) => r.created.map(|t| trf!("created {when}", when = ago(now.saturating_sub(t), t as i64))).unwrap_or_default(),
        (false, Some(t)) => ago(now.saturating_sub(t), t as i64),
        (false, None) => String::new(),
    }
}

/// An in-flight write still needs polling and a Stop button after disconnect.
/// Keep the previous account's form and review out of the new account's view.
fn disconnected_send(ui: &mut Ui, state: &mut State, widgets: &mut Widgets) -> bool {
    if state.live || !state.sending() {
        return false;
    }
    pages::busy_line(ui, tr("Sending the request"));
    for panel in [&mut state.release, &mut state.workflow] {
        if let Some(write) = &panel.write
            && button(ui, widgets, "delivery-stop", tr("Stop"), false, !panel.stopping)
        {
            write.cancel();
            panel.stopping = true;
        }
    }
    true
}

/// Actions → Run workflow: its form in place of the runs, and its review dialog.
pub(crate) fn workflow(ui: &mut Ui, tab: &mut Tab, open: bool, intents: &mut Vec<Intent>, widgets: &mut Widgets) -> bool {
    let state = &mut tab.delivery;
    if disconnected_send(ui, state, widgets) {
        return true;
    }
    if !state.running_workflow() && !open {
        if let Some(text) = state.workflow.success.clone() {
            Frame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 10 }).show(ui, |ui| {
                if pages::done_strip(ui, GREEN(), &text, widgets, "delivery-success") {
                    state.workflow.success = None;
                }
            });
        }
        return false;
    }
    if open {
        let reference = actions::current_branch(tab).unwrap_or_default();
        let state = &mut tab.delivery;
        state.workflow.edit(GitHubRequest::Run {
            workflow: String::new(),
            reference,
            inputs: BTreeMap::new(),
        });
        state.inputs.clear();
        state.workflows.clear();
        if state.live {
            state.workflow.ask(ui.ctx(), Command::Workflows);
        }
    }
    let state = &mut tab.delivery;
    Frame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 16 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        if !state.live {
            if let Some(r) = pages::notice_strip(ui, MUTED(), tr("Connect a GitHub.com account to make changes."), Some(tr("Accounts"))) {
                control(widgets, "delivery-connect", &r, ui.clip_rect());
                if r.clicked() {
                    intents.push(Intent::Actions(ActionsIntent::Connect {
                        host: ForgeProvider::GitHub,
                        server: "https://github.com".into(),
                    }));
                }
            }
            ui.add_space(8.0);
            if button(ui, widgets, "delivery-back", tr("Cancel"), false, !state.workflow.busy()) {
                state.workflow = Panel::default();
            }
        } else {
            form::workflow(ui, state, widgets);
        }
    });
    review::show(ui.ctx(), state, false, &HashMap::new(), widgets);
    true
}

/// The Run workflow review alone, for when Actions can't show its form: a review still
/// open, or still sending, must stay on screen.
pub(crate) fn workflow_review(ui: &mut Ui, tab: &mut Tab, widgets: &mut Widgets) {
    if !disconnected_send(ui, &mut tab.delivery, widgets) {
        review::show(ui.ctx(), &mut tab.delivery, false, &HashMap::new(), widgets);
    }
}

/// The Releases page.
pub(crate) fn releases(ui: &mut Ui, tab: &mut Tab, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    ui.set_clip_rect(ui.clip_rect().intersect(ui.available_rect_before_wrap()));
    if disconnected_send(ui, &mut tab.delivery, widgets) {
        return;
    }
    let compact = ui.available_width() < COMPACT;
    let local = form::Local::read(tab);
    let state = &mut tab.delivery;
    header(ui, state, &local, compact, intents, widgets);
    let Some((repo, _)) = state.scope.clone() else {
        not_ready(ui, state, &local, intents, widgets);
        return;
    };
    page(ui, state, &local, &repo, compact, intents, widgets);
    // Drawn last on every path: an open review never blocks the window unseen, and its
    // controls win the names the page shares with it.
    review::show(ui.ctx(), state, true, &local.subjects, widgets);
}

/// What the page shows below its header, when it has a GitHub.com repository.
#[allow(clippy::too_many_arguments)]
fn page(ui: &mut Ui, state: &mut State, local: &form::Local, repo: &ForgeRepository, compact: bool, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    if !state.live {
        Frame::new().inner_margin(Margin { left: 24, right: 24, top: 0, bottom: 10 }).show(ui, |ui| {
            let text = tr("Signed in to read. Connect GitHub to make drafts or publish.");
            if let Some(r) = pages::notice_strip(ui, MUTED(), text, Some(&trf!("Connect {name}", name = "GitHub"))) {
                control(widgets, "delivery-connect", &r, ui.clip_rect());
                if r.clicked() {
                    intents.push(Intent::Actions(ActionsIntent::Connect {
                        host: ForgeProvider::GitHub,
                        server: "https://github.com".into(),
                    }));
                }
            }
        });
    }
    let drafting = state.drafting && state.draft.is_some();
    if state.releases.is_empty() && state.draft.is_none() {
        if state.list_error.is_none() && (state.reads == 0 || state.list.is_some()) {
            actions::placeholder_rows(ui, tr("Reading releases"));
            return;
        }
        if state.list_error.is_none() {
            let live = state.live;
            let mut start = false;
            actions::guided_state(
                ui,
                Icon::Tag,
                tr("No releases yet"),
                tr("Make a draft, add the files people download, then publish it."),
                (tr("How releases work"), "delivery-guide"),
                widgets,
                |ui, widgets| {
                    if live {
                        start = button(ui, widgets, "delivery-new-empty", tr("New draft"), true, true);
                    }
                },
            );
            if start {
                state.new_draft(local.default.clone());
            }
            return;
        }
    }
    if !state.releases.is_empty() {
        filters(ui, state, compact, widgets);
    }
    let body = ui.available_rect_before_wrap();
    let margin = if compact { 16.0 } else { 24.0 };
    let body = Rect::from_min_max(pos2(body.left() + margin, body.top()), pos2(body.right() - margin, body.bottom() - 14.0));
    let now = actions::now_seconds();
    // A window too short for the cards still shows an open review below.
    if body.height() >= 60.0 {
        if !compact {
            let width = (body.width() * 0.38).clamp(300.0, 460.0);
            let left = Rect::from_min_max(body.min, pos2(body.left() + width, body.bottom()));
            let right = Rect::from_min_max(pos2(left.right() + 14.0, body.top()), body.max);
            list_card(ui, left, state, compact, now, widgets);
            if right.width() > 200.0 {
                details_card(ui, right, state, local, repo, now, intents, widgets);
            }
        } else if state.focused && (drafting || state.selected_release().is_some()) {
            let mut child = ui.new_child(UiBuilder::new().max_rect(body).layout(Layout::top_down(Align::Min)));
            let r = child.add(Button::new(RichText::new(tr("‹ Releases")).size(12.5).color(BLUE())).frame(false));
            control(widgets, "delivery-back", &r, child.clip_rect());
            let back = r.clicked();
            let rest = Rect::from_min_max(pos2(body.left(), child.cursor().top() + 4.0), body.max);
            details_card(ui, rest, state, local, repo, now, intents, widgets);
            if back {
                state.focused = false;
            }
        } else {
            list_card(ui, body, state, compact, now, widgets);
        }
        ui.allocate_rect(body, Sense::hover());
    }
}

fn header(ui: &mut Ui, state: &mut State, local: &form::Local, compact: bool, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    let subtitle = match &state.scope {
        Some((r, _)) if !state.live => trf!("{service} · {repository} · read only", service = "GitHub Releases", repository = r.path()),
        Some((r, s)) if !compact => {
            trf!("{service} · {repository} · signed in as {account}", service = "GitHub Releases", repository = r.path(), account = s.login())
        }
        Some((r, _)) => format!("GitHub Releases · {}", r.path()),
        None => match &local.github_path {
            Some(path) => format!("GitHub · {path}"),
            None => tr("No GitHub.com remote").to_owned(),
        },
    };
    let reading = state.list.is_some();
    let mut refresh = false;
    let mut open = None;
    let mut start = false;
    pages::header_with(
        ui,
        |p, tile| icon(p, tile.shrink(10.0), Icon::Tag, BLUE()),
        tr("Releases"),
        &subtitle,
        |ui| {
            let Some((repo, _)) = &state.scope else { return };
            // Right to left: Open on GitHub at the edge, Refresh, then New draft.
            if compact {
                let r = crate::chrome::icon_button(ui, Icon::External, true, false, 28.0).on_hover_text(trf!("Open on {host}", host = "GitHub"));
                control(widgets, "delivery-open", &r, ui.clip_rect());
                if r.clicked() {
                    open = Some(repo.releases_url());
                }
            } else if actions::external_button(ui, &trf!("Open on {host}", host = "GitHub"), widgets, "delivery-open") {
                open = Some(repo.releases_url());
            }
            if reading {
                let (rect, _) = ui.allocate_exact_size(vec2(28.0, 28.0), Sense::hover());
                ui.put(rect.shrink(6.0), Spinner::new());
            } else {
                let r = crate::chrome::icon_button(ui, Icon::Refresh, true, false, 28.0).on_hover_text(tr("Refresh"));
                control(widgets, "delivery-refresh", &r, ui.clip_rect());
                refresh = r.clicked();
            }
            if state.live {
                start = button(ui, widgets, "delivery-new", tr("New draft"), true, true);
            }
        },
    );
    if let Some(url) = open {
        intents.push(Intent::Actions(ActionsIntent::Open(url)));
    }
    if refresh {
        state.want = Some(1);
        state.list_error = None;
    }
    if start {
        state.new_draft(local.default.clone());
    }
}

/// The page when it can't list releases: what stands in the way and the one step that helps.
fn not_ready(ui: &mut Ui, state: &State, local: &form::Local, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    let guide = (tr("How releases work"), "delivery-guide");
    match &state.reach {
        Some(Reach::SigningIn) => actions::placeholder_rows(ui, tr("Reading releases")),
        // An account is remembered, but GitHub refused it: the account needs fixing.
        Some(Reach::Rejected { host, server }) => actions::guided_state(
            ui,
            Icon::Lock,
            &trf!("{host} didn't accept the remembered account", host = crate::ci_checks::host_name(*host)),
            &trf!("Rocket couldn't sign in to {server} with it. Check the account in Accounts.", server),
            guide,
            widgets,
            |ui, widgets| {
                if button(ui, widgets, "delivery-accounts", tr("Accounts"), true, true) {
                    intents.push(Intent::Preferences(crate::preferences::Page::Accounts));
                }
            },
        ),
        Some(Reach::Unreachable { host, server }) => actions::guided_state(
            ui,
            Icon::Warning,
            &trf!("Couldn't reach {server}", server),
            &trf!("Rocket signs in to {host} again in a few minutes.", host = crate::ci_checks::host_name(*host)),
            guide,
            widgets,
            |ui, widgets| {
                if button(ui, widgets, "delivery-sign-in", tr("Try again"), false, true) {
                    intents.push(Intent::Actions(ActionsIntent::RetrySignIn));
                }
            },
        ),
        _ if local.github_path.is_some() => {
            let path = local.github_path.clone().unwrap_or_default();
            actions::guided_state(
                ui,
                Icon::Remote,
                tr("Connect GitHub to manage releases"),
                &trf!(
                    "This repository is on {site} as {path}. Rocket lists its releases and makes drafts with your GitHub account.",
                    site = "github.com",
                    path
                ),
                guide,
                widgets,
                |ui, widgets| {
                    if button(ui, widgets, "delivery-connect", &trf!("Connect {name}", name = "GitHub"), true, true) {
                        intents.push(Intent::Actions(ActionsIntent::Connect {
                            host: ForgeProvider::GitHub,
                            server: "https://github.com".into(),
                        }));
                    }
                },
            );
        }
        _ => actions::guided_state(
            ui,
            Icon::Tag,
            tr("Releases need a GitHub.com remote"),
            tr("Add a remote on github.com, or open a repository that has one."),
            guide,
            widgets,
            |ui, widgets| {
                if button(ui, widgets, "delivery-remotes", tr("Open Remotes"), false, true) {
                    intents.push(Intent::View(View::Remotes));
                }
            },
        ),
    }
}

/// All, Drafts and Pre-releases, with how many of each are loaded.
fn filters(ui: &mut Ui, state: &mut State, compact: bool, widgets: &mut Widgets) {
    let counts = [
        state.releases.len(),
        state.releases.iter().filter(|r| Show::Drafts.includes(r)).count(),
        state.releases.iter().filter(|r| Show::Prereleases.includes(r)).count(),
    ];
    let margin = if compact { 16 } else { 24 };
    Frame::new().inner_margin(Margin { left: margin, right: margin, top: 0, bottom: 10 }).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.horizontal(|ui| {
            let items = [
                (tr("All"), counts[0], state.show == Show::All),
                (tr("Drafts"), counts[1], state.show == Show::Drafts),
                (tr("Pre-releases"), counts[2], state.show == Show::Prereleases),
            ];
            let r = pages::count_segments(ui, &items);
            for (response, (show, key)) in r.iter().zip([
                (Show::All, "delivery-show-all"),
                (Show::Drafts, "delivery-show-drafts"),
                (Show::Prereleases, "delivery-show-prereleases"),
            ]) {
                control(widgets, key, response, ui.clip_rect());
                if response.clicked() {
                    state.show = show;
                }
            }
        });
    });
}

/// The releases, newest first, the selected one marked, Load more at the foot.
fn list_card(ui: &mut Ui, rect: Rect, state: &mut State, compact: bool, now: u64, widgets: &mut Widgets) {
    ui.painter().rect(rect, 8.0, VIEW_BG(), Stroke::new(1.0, CARD_STROKE()), StrokeKind::Inside);
    let footer = 40.0;
    let mut child = ui.new_child(UiBuilder::new().max_rect(rect.shrink(1.0)).layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
    let shown: Vec<usize> = (0..state.releases.len()).filter(|&i| state.show.includes(&state.releases[i])).collect();
    let mut clicked = None;
    let mut new_row = false;
    let mut retry = false;
    let area = ScrollArea::vertical()
        .id_salt("delivery-releases")
        .max_height((rect.height() - footer - 2.0).max(40.0))
        .auto_shrink([false, false])
        .show(&mut child, |ui| {
            ui.spacing_mut().item_spacing.y = 0.0;
            if let Some(error) = &state.list_error {
                Frame::new().inner_margin(Margin::same(12)).show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    pages::callout(ui, RED(), &format!("{} {error}", tr("Couldn't read releases.")));
                    ui.add_space(8.0);
                    retry = button(ui, widgets, "delivery-retry", tr("Try again"), false, state.list.is_none());
                });
            }
            if let Some(draft) = &state.draft {
                let r = new_draft_row(ui, draft, state.drafting, compact);
                control(widgets, "delivery-new-row", &r, ui.clip_rect());
                new_row = r.clicked();
            }
            if shown.is_empty() && !state.releases.is_empty() {
                ui.add_space(18.0);
                ui.horizontal(|ui| {
                    ui.add_space(14.0);
                    let words = match state.show {
                        Show::Drafts => tr("No drafts among the loaded releases."),
                        _ => tr("No pre-releases among the loaded releases."),
                    };
                    ui.label(RichText::new(words).size(12.5).color(HINT()));
                });
            }
            for (n, &i) in shown.iter().enumerate() {
                let r = &state.releases[i];
                let selected = !state.drafting && state.selected == Some(r.id);
                let line = n > 0 || state.draft.is_some();
                let response = release_row(ui, r, selected, state.latest == Some(r.id), compact, now, line);
                control(widgets, format!("delivery-release-{}", r.id), &response, ui.clip_rect());
                if response.clicked() {
                    clicked = Some(r.id);
                }
            }
        });
    pages::region(widgets, "delivery-list-scroll", area.inner_rect.intersect(ui.clip_rect()), true);
    if let Some(id) = clicked {
        state.select(id);
    }
    if new_row {
        state.drafting = true;
        state.focused = true;
    }
    if retry {
        state.want = Some(1);
        state.list_error = None;
    }
    // Footer: how many show, and Load more while GitHub has older releases.
    let foot = Rect::from_min_max(pos2(rect.left(), rect.bottom() - footer), rect.max);
    ui.painter().hline(foot.x_range(), foot.top(), Stroke::new(1.0, CARD_LINE()));
    let words = match (shown.len(), state.releases.len()) {
        (s, n) if s == n => trf!("Releases: {count}", count = n),
        (s, n) => trf!("{shown} of {total} shown", shown = s, total = n),
    };
    ui.painter().text(pos2(foot.left() + 12.0, foot.center().y), Align2::LEFT_CENTER, words, FontId::proportional(12.0), HINT());
    let loading = state.list.as_ref().is_some_and(|(page, _)| *page > 1);
    if state.more || loading {
        let mut child = ui.new_child(UiBuilder::new().max_rect(foot.shrink2(vec2(8.0, 6.0))).layout(Layout::right_to_left(Align::Center)));
        if loading {
            child.spinner();
        } else {
            let r = child.add_enabled(state.list.is_none(), Button::new(RichText::new(tr("Load more")).size(12.5).color(BLUE())).frame(false));
            control(widgets, "delivery-load-more", &r, child.clip_rect());
            if r.clicked() {
                state.want = Some(state.pages + 1);
            }
        }
    }
    ui.allocate_rect(rect, Sense::hover());
}

/// The row of the New draft being written, above the releases.
fn new_draft_row(ui: &mut Ui, draft: &Draft, selected: bool, compact: bool) -> Response {
    let height = if compact { 46.0 } else { 52.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if selected {
        painter.rect_filled(rect, 0.0, SELECTED());
        painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, BLUE());
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, HOVER());
    }
    icon(&painter, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(15.0, 15.0)), Icon::Tag, BLUE());
    let left = rect.left() + 40.0;
    let mut job = text::LayoutJob::default();
    job.append(tr("New draft"), 0.0, TextFormat::simple(semibold(13.0), TEXT()));
    if !draft.tag.trim().is_empty() {
        job.append(&format!("  {}", draft.tag.trim()), 0.0, TextFormat::simple(FontId::proportional(12.5), MUTED()));
    }
    job.wrap = text::TextWrapping::truncate_at_width((rect.right() - 12.0 - left).max(20.0));
    let title = painter.layout_job(job);
    painter.galley(pos2(left, rect.center().y - 9.0 - title.size().y / 2.0), title, TEXT());
    painter.text(pos2(left, rect.center().y + 9.0), Align2::LEFT_CENTER, tr("Not saved yet"), FontId::proportional(12.0), HINT());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, tr("New draft")));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

fn release_row(ui: &mut Ui, r: &GitHubRelease, selected: bool, latest: bool, compact: bool, now: u64, line: bool) -> Response {
    let height = if compact { 46.0 } else { 52.0 };
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::click());
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    if line {
        painter.hline(rect.x_range(), rect.top(), Stroke::new(1.0, CARD_LINE()));
    }
    if selected {
        painter.rect_filled(rect, 0.0, SELECTED());
        painter.rect_filled(Rect::from_min_size(rect.min, vec2(3.0, rect.height())), 0.0, BLUE());
    } else if response.hovered() {
        painter.rect_filled(rect, 0.0, HOVER());
    }
    icon(&painter, Rect::from_center_size(pos2(rect.left() + 22.0, rect.center().y), vec2(15.0, 15.0)), Icon::Tag, tint(r, latest));
    let right = rect.right() - 12.0;
    let top = rect.center().y - 9.0;
    let bottom = rect.center().y + 9.0;
    // The right column: the pill, then when.
    let mut text_right = right;
    if let Some((text, color)) = pill(r, latest) {
        text_right = paint_pill(&painter, pos2(right, top), text, color).left() - 8.0;
    }
    let when = painter.layout_no_wrap(row_when(r, now), FontId::proportional(12.0), HINT());
    let detail_right = right - when.size().x - 12.0;
    painter.galley(pos2(right - when.size().x, bottom - when.size().y / 2.0), when, HINT());
    let left = rect.left() + 40.0;
    let mut job = text::LayoutJob::default();
    job.append(&r.tag, 0.0, TextFormat::simple(semibold(13.0), TEXT()));
    if !r.title.is_empty() && r.title != r.tag {
        job.append(&format!("  {}", r.title), 0.0, TextFormat::simple(FontId::proportional(12.5), MUTED()));
    }
    job.wrap = text::TextWrapping::truncate_at_width((text_right - left).max(20.0));
    let title = painter.layout_job(job);
    painter.galley(pos2(left, top - title.size().y / 2.0), title, TEXT());
    let mut job = text::LayoutJob::simple_singleline(row_detail(r), FontId::proportional(12.0), HINT());
    job.wrap = text::TextWrapping::truncate_at_width((detail_right - left).max(20.0));
    let detail = painter.layout_job(job);
    painter.galley(pos2(left, bottom - detail.size().y / 2.0), detail, HINT());
    response.widget_info(|| WidgetInfo::selected(Role::Button, true, selected, &r.tag));
    response.on_hover_cursor(CursorIcon::PointingHand)
}

/// The selected release, or the New draft form.
#[allow(clippy::too_many_arguments)]
fn details_card(ui: &mut Ui, rect: Rect, state: &mut State, local: &form::Local, repo: &ForgeRepository, now: u64, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    ui.painter().rect(rect, 8.0, VIEW_BG(), Stroke::new(1.0, CARD_STROKE()), StrokeKind::Inside);
    // Text edits also keep undo history in egui, outside the draft itself.
    let login = state.scope.as_ref().map(|(_, session)| session.login());
    let mut child = ui.new_child(UiBuilder::new()
        .id_salt((repo.config().server(), repo.config().fixture_port(), repo.path(), login))
        .max_rect(rect.shrink2(vec2(18.0, 14.0)))
        .layout(Layout::top_down(Align::Min)));
    child.set_clip_rect(rect.shrink(1.0).intersect(ui.clip_rect()));
    let ui = &mut child;
    if state.drafting && state.draft.is_some() {
        form::draft(ui, state, local, intents, widgets);
        return;
    }
    let Some(r) = state.selected_release().cloned() else {
        ui.painter().text(rect.center(), Align2::CENTER_CENTER, tr("Choose a release to see its files and notes."), FontId::proportional(12.5), HINT());
        return;
    };
    let latest = state.latest == Some(r.id);
    let area = ScrollArea::vertical().id_salt(("delivery-release", r.id)).auto_shrink([false, false]).show(ui, |ui| {
        // Room for the scroll bar, which floats over the content's right edge.
        ui.set_width(ui.available_width() - 10.0);
        ui.spacing_mut().item_spacing.y = 10.0;
        published_strip(ui, state, repo, &r, widgets);
        // Title, then the tag, who and when.
        ui.horizontal(|ui| {
            ui.spacing_mut().item_spacing.x = 8.0;
            let (mark, _) = ui.allocate_exact_size(vec2(18.0, 18.0), Sense::hover());
            icon(ui.painter(), mark.shrink(1.0), Icon::Tag, tint(&r, latest));
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                if actions::external_button(ui, tr("Open in browser"), widgets, "delivery-open-release") {
                    intents.push(Intent::Actions(ActionsIntent::Open(release_link(repo, &r))));
                }
                ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                    let title = if r.title.is_empty() { &r.tag } else { &r.title };
                    ui.add(Label::new(RichText::new(title).font(semibold(16.0))).truncate());
                    if let Some((text, color)) = pill(&r, latest) {
                        pill_widget(ui, text, color);
                    }
                });
            });
        });
        let when = match (r.draft, r.published.or(r.created), &r.author) {
            (true, Some(t), Some(account)) => trf!("{tag} · created by {account} · {when}", tag = r.tag, account, when = ago(now.saturating_sub(t), t as i64)),
            (false, Some(t), Some(account)) => trf!("{tag} · published by {account} · {when}", tag = r.tag, account, when = ago(now.saturating_sub(t), t as i64)),
            (_, Some(t), None) => format!("{} · {}", r.tag, ago(now.saturating_sub(t), t as i64)),
            _ => r.tag.clone(),
        };
        ui.label(RichText::new(when).size(12.5).color(HINT()));
        commit_line(ui, &r, local, intents, widgets);
        if r.draft {
            publish_box(ui, state, &r, widgets);
        }
        files(ui, state, &r, intents, widgets);
        ui.add_space(2.0);
        ui.label(RichText::new(tr("Release notes")).font(semibold(13.0)));
        if r.notes.trim().is_empty() {
            ui.label(RichText::new(tr("No release notes.")).size(12.5).color(HINT()));
        } else {
            notes::show(ui, &r.notes, 13.0);
        }
        ui.add_space(6.0);
    });
    pages::region(widgets, "delivery-scroll", area.inner_rect.intersect(ui.clip_rect()), true);
}

/// The release's commit, its subject and branch, and Show in Commits when history has it.
fn commit_line(ui: &mut Ui, r: &GitHubRelease, local: &form::Local, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    let sha = (r.target.len() == 40 && r.target.bytes().all(|b| b.is_ascii_hexdigit())).then(|| r.target.to_ascii_lowercase());
    // A target that is a branch: GitHub uses its newest commit when the release is published.
    let branch = (sha.is_none() && !r.target.is_empty()).then(|| r.target.clone());
    let commit = sha.or_else(|| local.branches.iter().find(|b| Some(&b.name) == branch.as_ref() && r.draft).map(|b| b.commit.clone()));
    if commit.is_none() && branch.is_none() {
        return;
    }
    ui.horizontal(|ui| {
        ui.spacing_mut().item_spacing.x = 8.0;
        let (mark, _) = ui.allocate_exact_size(vec2(14.0, 14.0), Sense::hover());
        icon(ui.painter(), mark, Icon::Commit, HINT());
        let loaded = commit.as_ref().is_some_and(|c| local.subjects.contains_key(c));
        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
            if let Some(commit) = &commit {
                let r = ui.add_enabled(loaded, Button::new(RichText::new(tr("Show in Commits")).size(12.5).color(if loaded { BLUE() } else { FAINT() })).frame(false));
                let r = r.on_disabled_hover_text(tr("This commit isn't in the loaded history. Fetch, then try again."));
                control(widgets, "delivery-show-commit", &r, ui.clip_rect());
                if r.clicked() {
                    intents.push(Intent::Actions(ActionsIntent::ShowCommit(commit.clone())));
                }
            }
            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                if let Some(commit) = &commit {
                    ui.label(RichText::new(&commit[..7]).monospace().size(12.0).background_color(RAISED()));
                    if let Some(subject) = local.subjects.get(commit) {
                        ui.add(Label::new(RichText::new(subject).size(12.5).color(TEXT_SOFT())).truncate());
                    }
                }
                if let Some(branch) = &branch {
                    let width = ui.painter().layout_no_wrap(branch.clone(), FontId::proportional(11.5), BLUE()).size().x.min(220.0) + 14.0;
                    let (chip, _) = ui.allocate_exact_size(vec2(width, 20.0), Sense::hover());
                    actions::branch_chip(ui.painter(), pos2(chip.left(), chip.center().y), branch, chip.width());
                }
            });
        });
    });
}

/// A draft's next step: publishing, whether it becomes the latest release, and the review.
fn publish_box(ui: &mut Ui, state: &mut State, r: &GitHubRelease, widgets: &mut Widgets) {
    let live = state.live;
    let ready = live && !state.release.busy() && !state.release.reviewing;
    let replaces = state.latest_tag().filter(|tag| *tag != r.tag).map(str::to_owned);
    let mut publish = false;
    Frame::new()
        .fill(BLUE().gamma_multiply(0.06))
        .stroke(Stroke::new(1.0, BLUE().gamma_multiply(0.3)))
        .corner_radius(8)
        .inner_margin(Margin::symmetric(14, 10))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.0;
            ui.horizontal_wrapped(|ui| {
                ui.label(RichText::new(tr("Not published yet")).font(semibold(13.0)));
                ui.label(RichText::new(tr("Only people with push access can see a draft.")).size(12.5).color(HINT()));
            });
            // The choice, then the action at the end of the row, or under it when the
            // card is too narrow for both.
            let mut choice = |ui: &mut Ui, widgets: &mut Widgets| {
                if r.prerelease {
                    ui.label(RichText::new(tr("A pre-release is never the latest release.")).size(12.5).color(HINT()));
                } else {
                    let check = ui.add_enabled(live, Checkbox::new(&mut state.make_latest, tr("Make it the latest release")));
                    control(widgets, "delivery-latest", &check, ui.clip_rect());
                    if let Some(tag) = &replaces {
                        ui.label(RichText::new(trf!("replaces {tag}", tag)).size(12.5).color(HINT()));
                    }
                }
            };
            let label = tr("Review and publish");
            let words = if r.prerelease {
                tr("A pre-release is never the latest release.").to_owned()
            } else {
                format!("{}    {}", tr("Make it the latest release"), replaces.as_deref().map(|tag| trf!("replaces {tag}", tag)).unwrap_or_default())
            };
            let needed = ui.painter().layout_no_wrap(words, FontId::proportional(12.5), TEXT()).size().x + 40.0 + pages::button_width(ui, label, 0.0);
            let one_row = ui.available_width() >= needed;
            if !one_row {
                ui.horizontal_wrapped(|ui| choice(ui, widgets));
            }
            ui.horizontal(|ui| {
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    let b = pages::primary(ui, ready, label);
                    let b = if live { b } else { b.on_disabled_hover_text(tr("Connect a GitHub.com account to make changes.")) };
                    control(widgets, "delivery-publish", &b, ui.clip_rect());
                    publish = b.clicked();
                    if one_row {
                        ui.with_layout(Layout::left_to_right(Align::Center), |ui| choice(ui, widgets));
                    }
                });
            });
        });
    if publish {
        state.release.edit(GitHubRequest::Publish {
            release_id: r.id,
            latest: state.make_latest && !r.prerelease,
        });
        state.release.ask(ui.ctx(), Command::Preview);
    }
}

/// The release's files: name, size, downloads once published and SHA-256, with Add file
/// for a draft and the upload running in its own row.
fn files(ui: &mut Ui, state: &mut State, r: &GitHubRelease, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    let add = r.draft && state.live;
    let ready = !state.release.busy() && !state.release.reviewing;
    let uploading = match &state.release.form {
        Some(GitHubRequest::Upload { release_id, .. }) if *release_id == r.id && state.release.write.is_some() => state.uploading.clone(),
        _ => None,
    };
    let done = state.uploaded.as_ref().filter(|(id, ..)| *id == r.id).map(|(_, file, _)| file.clone());
    let mut rows: Vec<(String, u64, Option<u64>, Option<String>)> =
        r.assets.iter().map(|a| (a.name.clone(), a.size, (!r.draft).then_some(a.downloads), a.sha256.clone())).collect();
    // Until the list is read again, a finished upload shows from its own result.
    if let Some(file) = &done
        && !rows.iter().any(|(name, ..)| *name == file.name)
    {
        rows.push((file.name.clone(), file.size, None, Some(file.sha256.clone())));
    }
    ui.add_space(2.0);
    let mut pick = false;
    ui.horizontal(|ui| {
        ui.label(RichText::new(tr("Files")).font(semibold(13.0)));
        ui.label(RichText::new(rows.len().to_string()).size(12.5).color(HINT()));
        if add {
            ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                let b = pages::tool(ui, Icon::Plus, tr("Add file"), ready);
                control(widgets, "delivery-upload", &b, ui.clip_rect());
                pick = b.clicked();
            });
        }
    });
    if pick {
        // The app opens the picker; the file chosen starts the review.
        state.upload_for = Some(r.id);
        intents.push(Intent::Actions(ActionsIntent::PickAsset));
    }
    if rows.is_empty() && uploading.is_none() {
        let words = if r.draft { tr("No files yet. Add the files people download.") } else { tr("No files.") };
        ui.label(RichText::new(words).size(12.5).color(HINT()));
        return;
    }
    let downloads = !r.draft;
    Frame::new().fill(CARD()).stroke(Stroke::new(1.0, CARD_STROKE())).corner_radius(8).show(ui, |ui| {
        ui.set_width(ui.available_width());
        ui.spacing_mut().item_spacing.y = 0.0;
        let width = ui.available_width();
        // Columns from the right: copy, SHA-256, downloads, size; the name takes the rest.
        let sha_w = 150.0;
        let dl_w = if downloads { 84.0 } else { 0.0 };
        let size_w = 76.0;
        let cols = |rect: Rect| {
            let copy = Rect::from_min_max(pos2(rect.right() - 34.0, rect.top()), rect.max);
            let sha = Rect::from_min_max(pos2(copy.left() - sha_w, rect.top()), pos2(copy.left(), rect.bottom()));
            let dl = Rect::from_min_max(pos2(sha.left() - dl_w, rect.top()), pos2(sha.left(), rect.bottom()));
            let size = Rect::from_min_max(pos2(dl.left() - size_w, rect.top()), pos2(dl.left(), rect.bottom()));
            let name = Rect::from_min_max(pos2(rect.left() + 12.0, rect.top()), pos2(size.left() - 10.0, rect.bottom()));
            (name, size, dl, sha, copy)
        };
        let (head, _) = ui.allocate_exact_size(vec2(width, 28.0), Sense::hover());
        let (name, size, dl, sha, _) = cols(head);
        let p = ui.painter();
        p.rect_filled(head, CornerRadius { nw: 8, ne: 8, sw: 0, se: 0 }, RAISED().gamma_multiply(0.5));
        let font = FontId::proportional(12.0);
        p.text(pos2(name.left(), head.center().y), Align2::LEFT_CENTER, tr("Name"), font.clone(), HINT());
        p.text(pos2(size.right() - 10.0, head.center().y), Align2::RIGHT_CENTER, tr("Size"), font.clone(), HINT());
        if downloads {
            p.text(pos2(dl.right() - 12.0, head.center().y), Align2::RIGHT_CENTER, tr("Downloads"), font.clone(), HINT());
        }
        p.text(pos2(sha.left() + 6.0, head.center().y), Align2::LEFT_CENTER, "SHA-256", font.clone(), HINT());
        for (i, (file, bytes, count, digest)) in rows.iter().enumerate() {
            let (row, _) = ui.allocate_exact_size(vec2(width, 34.0), Sense::hover());
            let (name, size, dl, sha, copy) = cols(row);
            let p = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
            p.hline(row.x_range(), row.top(), Stroke::new(1.0, CARD_LINE()));
            icon(&p, Rect::from_center_size(pos2(name.left() + 7.0, row.center().y), vec2(13.0, 13.0)), Icon::File, HINT());
            let mut job = text::LayoutJob::simple_singleline(file.clone(), FontId::proportional(12.5), TEXT());
            job.wrap = text::TextWrapping::truncate_at_width((name.width() - 22.0).max(20.0));
            let galley = p.layout_job(job);
            p.galley(pos2(name.left() + 22.0, row.center().y - galley.size().y / 2.0), galley, TEXT());
            p.text(pos2(size.right() - 10.0, row.center().y), Align2::RIGHT_CENTER, file_size(*bytes), FontId::proportional(12.5), MUTED());
            if let Some(count) = count {
                p.text(pos2(dl.right() - 12.0, row.center().y), Align2::RIGHT_CENTER, pages::number_text(*count as usize), FontId::proportional(12.5), MUTED());
            }
            let just = done.as_ref().is_some_and(|d| d.name == *file);
            let mut x = sha.left() + 6.0;
            if just {
                icon(&p, Rect::from_center_size(pos2(x + 6.0, row.center().y), vec2(12.0, 12.0)), Icon::Check, GREEN());
                x += 16.0;
                ui.ctx().request_repaint_after(Duration::from_millis(500));
                pages::region(widgets, "delivery-uploaded", row.intersect(ui.clip_rect()), true);
            }
            match digest {
                Some(hash) => {
                    p.text(pos2(x, row.center().y), Align2::LEFT_CENTER, short_hash(hash), FontId::monospace(11.5), MUTED());
                    let b = ui.put(copy.shrink2(vec2(5.0, 5.0)), Button::new("").frame(false));
                    icon(ui.painter(), Rect::from_center_size(b.rect.center(), vec2(13.0, 13.0)), Icon::Copy, if b.hovered() { TEXT() } else { HINT() });
                    let b = b.on_hover_text(tr("Copy"));
                    control(widgets, format!("delivery-copy-{i}"), &b, ui.clip_rect());
                    if b.clicked() {
                        ui.ctx().copy_text(hash.clone());
                    }
                }
                None => {
                    p.text(pos2(x, row.center().y), Align2::LEFT_CENTER, "—", FontId::proportional(12.5), FAINT());
                }
            }
        }
        if let Some((_, file, total)) = &uploading {
            upload_row(ui, state, file, *total, width, widgets);
        }
    });
}

/// The upload's own row: progress and Stop, then GitHub's SHA-256 check.
fn upload_row(ui: &mut Ui, state: &mut State, file: &str, total: u64, width: f32, widgets: &mut Widgets) {
    let (row, _) = ui.allocate_exact_size(vec2(width, 38.0), Sense::hover());
    let p = ui.painter().with_clip_rect(row.intersect(ui.clip_rect()));
    p.hline(row.x_range(), row.top(), Stroke::new(1.0, CARD_LINE()));
    p.rect_filled(row.shrink(1.0), 0.0, BLUE().gamma_multiply(0.04));
    icon(&p, Rect::from_center_size(pos2(row.left() + 19.0, row.center().y), vec2(13.0, 13.0)), Icon::File, HINT());
    let right = row.right() - 10.0;
    let panel = &mut state.release;
    // Once every byte is on GitHub the outcome is GitHub's: Stop is gone. Before that,
    // while the file is copied and hashed and while it transfers, Stop ends it.
    let checking = matches!(panel.stage, Some(GitHubUploadProgress::Verifying | GitHubUploadProgress::Transferring(100)));
    let mut end = right;
    if !checking {
        let label = if panel.stopping { tr("Stopping") } else { tr("Stop") };
        let width = pages::button_width(ui, label, 52.0);
        let b = ui.put(Rect::from_min_max(pos2(right - width, row.top() + 6.0), pos2(right, row.bottom() - 6.0)), Button::new(label));
        control(widgets, "delivery-stop", &b, ui.clip_rect());
        if b.clicked()
            && !panel.stopping
            && let Some(task) = &panel.write
        {
            task.cancel();
            panel.stopping = true;
        }
        end = right - width - 8.0;
    }
    // A spinner and what is happening, ending at `end`; returns where the name must stop.
    let busy = |ui: &mut Ui, text: &str| {
        let galley = p.layout_no_wrap(text.to_owned(), FontId::proportional(12.5), MUTED());
        let x = end - galley.size().x;
        p.galley(pos2(x, row.center().y - galley.size().y / 2.0), galley, MUTED());
        ui.put(Rect::from_center_size(pos2(x - 14.0, row.center().y), vec2(14.0, 14.0)), Spinner::new());
        x - 30.0
    };
    let name_right = match panel.stage {
        _ if checking => {
            pages::region(widgets, "delivery-transferred", row.intersect(ui.clip_rect()), true);
            busy(ui, tr("Checking GitHub's SHA-256"))
        }
        Some(GitHubUploadProgress::Transferring(percent)) => {
            let done = total * u64::from(percent) / 100;
            let words = trf!("{percent}% · {done} of {total}", percent, done = file_size(done), total = file_size(total));
            let galley = p.layout_no_wrap(words, FontId::proportional(12.0), MUTED());
            let text_x = end - galley.size().x;
            p.galley(pos2(text_x, row.center().y - galley.size().y / 2.0), galley, MUTED());
            let bar = Rect::from_min_max(pos2(text_x - 150.0, row.center().y - 3.0), pos2(text_x - 12.0, row.center().y + 3.0));
            p.rect_filled(bar, 3.0, HAIRLINE());
            p.rect_filled(Rect::from_min_size(bar.min, vec2(bar.width() * f32::from(percent) / 100.0, bar.height())), 3.0, BLUE());
            pages::region(widgets, "delivery-progress", bar, true);
            bar.left() - 12.0
        }
        _ => busy(ui, tr("Preparing…")),
    };
    let mut job = text::LayoutJob::simple_singleline(file.to_owned(), FontId::proportional(12.5), TEXT());
    job.wrap = text::TextWrapping::truncate_at_width((name_right - row.left() - 34.0).max(20.0));
    let galley = p.layout_job(job);
    p.galley(pos2(row.left() + 34.0, row.center().y - galley.size().y / 2.0), galley, TEXT());
}

/// A green line in the release's card once it is published, with Copy link.
fn published_strip(ui: &mut Ui, state: &mut State, repo: &ForgeRepository, r: &GitHubRelease, widgets: &mut Widgets) {
    let Some(p) = state.published.as_ref().filter(|p| p.release == r.id) else { return };
    let text = if p.latest {
        trf!("Published. {tag} is now the latest release.", tag = p.tag)
    } else {
        trf!("Published {tag}.", tag = p.tag)
    };
    let copied = state.copied.is_some_and(|at| at.elapsed() < Duration::from_secs(2));
    if copied {
        ui.ctx().request_repaint_after(Duration::from_millis(500));
    }
    let label = if copied { tr("Copied") } else { tr("Copy link") };
    let (copy, close) = pages::done_strip_with(ui, GREEN(), &text, Some(label), widgets, "delivery-published");
    if copy {
        let link = if r.draft { repo.release_url(&p.tag) } else { release_link(repo, r) };
        ui.ctx().copy_text(link);
        state.copied = Some(Instant::now());
    }
    if close {
        state.published = None;
    }
}
