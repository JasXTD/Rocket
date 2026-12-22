use crate::{
    app::{DialogKind, Intent, Tab, UiControl},
    backend::Action,
    diff::{FilePatch, Kind, Line},
    i18n::{tr, trn},
    style::{self, *},
};
use eframe::egui::*;
use std::collections::{BTreeSet, HashMap};

pub(crate) fn patch_view(
    ui: &mut Ui,
    tab: &mut Tab,
    file_list: bool,
    writable: bool,
    widgets: &mut HashMap<String, UiControl>,
) -> Option<Intent> {
    tab.diff_tools.overview = Default::default();
    tab.diff_tools.follow(crate::general::options(ui.ctx()));
    // Placeholder states sit inside the pane's margins, not against its dividers.
    let placeholder = Frame::new().inner_margin(Margin::symmetric(14, 12));
    // After a background refresh the same selection's previous diff stays on screen,
    // read-only, until the reload arrives, instead of a spinner every time a file
    // changes. Image comparisons load their own previews, so they still wait.
    let reloading = tab.diff.is_some()
        && tab
            .patch
            .as_ref()
            .and_then(|p| p.files.get(tab.patch_file))
            .is_some_and(|f| f.image.is_none());
    let writable = writable && !reloading;
    let downloads = crate::preview_tab::downloads(tab);
    if tab.diff.is_some() && !reloading {
        let mut stop = false;
        // A preview first downloads the file versions this diff needs.
        if let Some(clicked) = crate::preview_tab::downloading(ui, downloads.as_ref(), tr("Downloading the changed files"), "diff-cancel", widgets) {
            stop = clicked;
        } else {
            crate::pages::loading_with(ui, tr("Loading diff…"), 34.0, |ui| {
                ui.add_space(6.0);
                let r = ui.button(tr("Stop"));
                widgets.insert("diff-cancel".into(), (&r).into());
                stop = r.clicked();
            });
        }
        if stop {
            tab.cancel_diff();
            tab.patch_error = Some(tr("Diff loading cancelled. Refresh or select a file to retry.").into());
        }
        return None;
    }
    if let Some(error) = &tab.patch_error {
        // Refresh reads the selected diff again, downloading what it needs.
        if let Some(retry) = crate::preview_tab::not_downloaded(ui, downloads.as_ref(), "diff-retry", widgets) {
            return retry.then_some(Intent::Refresh);
        }
        return placeholder.show(ui, |ui| {
            ui.colored_label(MUTED(), error);
            let retry = ui.button(tr("Retry"));
            widgets.insert("diff-retry".into(), (&retry).into());
            retry.clicked().then_some(Intent::RetryDiff)
        }).inner;
    }
    // A repository refresh precedes the diff worker and has its own lifecycle.
    let selected = match tab.view {
        crate::app::View::Changes => tab.selected_change.is_some(),
        _ => tab.selected_commit.is_some(),
    };
    let waiting = tab.loading() && selected;
    let Some(patch) = &mut tab.patch else {
        if waiting {
            crate::pages::loading(ui, tr("Reading the repository"));
        } else {
            placeholder.show(ui, |ui| ui.colored_label(MUTED(), tr("Select a file to view its diff.")));
        }
        return None;
    };
    if patch.limited {
        ui.colored_label(
            AMBER(),
            if tab.view == crate::app::View::Compare {
                tr("Preview limit reached. The file list is complete; this diff is truncated.")
            } else {
                tr("Preview limit reached. Review the complete file before staging.")
            },
        );
    }
    if let Some(notice) = &patch.notice
        && !patch
            .files
            .get(tab.patch_file)
            .is_some_and(|f| f.image.is_some())
    {
        ui.colored_label(MUTED(), notice);
    }
    if patch.files.is_empty() {
        ui.colored_label(MUTED(), tr("No patch content for this selection."));
        return None;
    }
    tab.patch_file = tab.patch_file.min(patch.files.len() - 1);
    if file_list {
        Panel::left(("patch-files", tab.id))
            .default_size(220.0)
            .size_range(140.0..=(ui.available_width() * 0.5).max(140.0))
            .resizable(true)
            .frame(style::frame())
            .show(ui, |ui| {
                ui.label(trn!(patch.files.len(), "{n} file changed", "{n} files changed"));
                ui.separator();
                // Offscreen rows are absent, so carry keyboard focus into the
                // newly visible row on the next frame. Reject old diff requests.
                let focus_id = ui.scope_id().with("patch-files-focus");
                let generation = patch.files[0].id;
                let focus = ui.data_mut(|data| data.remove_temp::<(u64, usize, bool)>(focus_id))
                    .filter(|(id, row, _)| *id == generation && *row < patch.files.len())
                    .map(|(_, row, scroll)| (row, scroll));
                let mut scroll = ScrollArea::vertical().id_salt("patch-files-scroll");
                if let Some((row, true)) = focus {
                    scroll = scroll.vertical_scroll_offset(row as f32 * (32.0 + ui.spacing().item_spacing.y));
                }
                scroll
                    .show_rows(ui, 32.0, patch.files.len(), |ui, rows| {
                        let visible_rows = rows.clone();
                        for i in rows {
                            let file = &patch.files[i];
                            let r = ui
                                .add_sized(
                                    [ui.available_width(), 32.0],
                                    Button::new(format!(
                                        "{}    +{}  −{}",
                                        file.label, file.added, file.removed
                                    ))
                                    .truncate()
                                    .selected(i == tab.patch_file),
                                )
                                .on_hover_text(&file.label);
                            if focus.is_some_and(|(row, _)| row == i) {
                                r.request_focus();
                                r.scroll_to_me(None);
                            }
                            if r.has_focus() {
                                let next = ui.input_mut(|input| {
                                    if input.consume_key(Modifiers::NONE, Key::Home) { Some(0) }
                                    else if input.consume_key(Modifiers::NONE, Key::End) { Some(patch.files.len() - 1) }
                                    else if input.consume_key(Modifiers::NONE, Key::ArrowUp) { Some(i.saturating_sub(1)) }
                                    else if input.consume_key(Modifiers::NONE, Key::ArrowDown) { Some((i + 1).min(patch.files.len() - 1)) }
                                    else { None }
                                });
                                if let Some(next) = next {
                                    tab.patch_file = next;
                                    ui.data_mut(|data| data.insert_temp(focus_id, (generation, next, !visible_rows.contains(&next))));
                                    ui.ctx().request_repaint();
                                }
                            }
                            if r.interact_rect.is_positive() {
                                widgets.insert(
                                    format!("patch-file-{i}"),
                                    UiControl {
                                        rect: r.interact_rect,
                                        enabled: r.enabled(),
                                    },
                                );
                            }
                            if r.clicked() {
                                tab.patch_file = i;
                                r.request_focus();
                            }
                        }
                    });
            });
    }
    let selectable = writable
        && !patch.limited
        && patch
            .review
            .as_ref()
            .is_some_and(|r| r.selection_unavailable().is_none());
    let mut action = None;
    CentralPanel::default()
        .frame(Frame::new().fill(VIEW_BG()).inner_margin(0))
        .show(ui, |ui| {
            let file = &mut patch.files[tab.patch_file];
            if let Some(summary) = &file.submodule {
                tab.image.clear();
                tab.diff_tools.invalidate();
                header_strip(ui, |ui| {
                    ui.label(RichText::new(&file.label).strong());
                    ui.small(tr("Submodule commits · local history only"));
                });
                ScrollArea::vertical().id_salt(("submodule-diff", file.id)).show(ui, |ui| {
                    Frame::new().inner_margin(14).show(ui, |ui| {
                        ui.horizontal_wrapped(|ui| {
                            ui.monospace(summary.before.as_ref().map_or(tr("Absent"), |id| id.as_str()));
                            ui.label("→");
                            ui.monospace(summary.after.as_ref().map_or(tr("Absent"), |id| id.as_str()));
                        });
                        if let Some(note) = &summary.notice { ui.colored_label(AMBER(), note); }
                        if summary.commits.is_empty() && summary.notice.is_none() { ui.label(tr("No commit changes; the submodule may have local file edits.")); }
                        for commit in &summary.commits {
                            ui.horizontal_wrapped(|ui| {
                                ui.colored_label(if commit.added { GREEN() } else { RED() }, if commit.added { tr("+ Added") } else { tr("− Removed") });
                                ui.monospace(&commit.id.as_str()[..9]);
                                ui.label(String::from_utf8_lossy(&commit.subject));
                            });
                            ui.separator();
                        }
                        ui.add_space(10.0);
                        ui.small(tr("Original gitlink diff"));
                        for line in file.lines.iter() { ui.monospace(&line.text); }
                    });
                });
                return;
            }
            if file.image.is_some() {
                tab.diff_tools.invalidate();
                header_strip(ui, |ui| {
                    ui.horizontal(|ui| {
                        if !tab.review_window { action = external_menu(ui, tab.view == crate::app::View::Changes, None, widgets); }
                        ui.add(Label::new(RichText::new(&file.label).strong()).truncate())
                            .on_hover_text(&file.label);
                    });
                });
                if let Some(snapshot) = &tab.snapshot
                    && tab.image.ui(ui, file, &snapshot.repository, widgets)
                {
                    action = Some(Intent::ReloadImage);
                }
                return;
            }
            tab.image.clear();
            // The layout follows the pane's width only, so a short pane keeps one row and
            // its full names: one row from 760 px, two below that, and under 440 px Split
            // for Side by side, with Words in the ··· menu.
            let pane = ui.available_width();
            let one_row = pane >= 760.0;
            let narrow = pane < 440.0;
            let words_in_menu = narrow && !tab.review_window;
            let editor = tab.view == crate::app::View::Changes;
            let split_label = if narrow { tr("Split") } else { tr("Side by side") };
            header_strip(ui, |ui| {
                // Rows take their height from interact_size when they start.
                ui.spacing_mut().interact_size.y = CONTROL;
                ui.spacing_mut().item_spacing = vec2(8.0, 6.0);
                if one_row {
                    // Everything but the path and Find, as laid out last pass: Find takes
                    // the free width, 200 to 360 px, and the path what is left after it.
                    let fixed_id = Id::unique(("diff-header-fixed", tab.id));
                    let fixed = ui.ctx().data(|d| d.get_temp::<f32>(fixed_id)).unwrap_or(440.0);
                    let path_width = ui
                        .painter()
                        .layout_no_wrap(file.label.clone(), TextStyle::Body.resolve(ui.style()), TEXT())
                        .size()
                        .x
                        .ceil()
                        + 1.0;
                    let room = ui.available_width() - fixed;
                    let find_width = (room - path_width).clamp(200.0, 360.0);
                    let path_room = (room - find_width).max(40.0).min(path_width);
                    ui.horizontal(|ui| {
                        if !tab.review_window {
                            action = external_menu(ui, editor, None, widgets);
                        }
                        let path = ui
                            .allocate_ui_with_layout(vec2(path_room, CONTROL), Layout::left_to_right(Align::Center), |ui| {
                                ui.add(Label::new(&file.label).truncate()).on_hover_text(&file.label);
                            })
                            .response;
                        ui.colored_label(GREEN(), format!("+{}", file.added));
                        ui.colored_label(RED(), format!("−{}", file.removed));
                        ui.separator();
                        layout_toggle(ui, &mut tab.split_diff, split_label, widgets);
                        ui.separator();
                        find_field(ui, &mut tab.diff_tools, find_width, widgets);
                        toggles(ui, &mut tab.diff_tools, file, true, widgets);
                        let measured = ui.min_rect().width() - path.rect.width() - find_width;
                        if (measured - fixed).abs() > 0.5 {
                            ui.ctx().data_mut(|d| d.insert_temp(fixed_id, measured));
                            ui.ctx().request_discard("Diff header measurement");
                        }
                    });
                } else {
                    // The file first, its counts at the right end.
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            ui.colored_label(RED(), format!("−{}", file.removed));
                            ui.colored_label(GREEN(), format!("+{}", file.added));
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                if !tab.review_window {
                                    let words = words_in_menu.then_some(&mut tab.diff_tools);
                                    action = external_menu(ui, editor, words, widgets);
                                }
                                ui.add(Label::new(&file.label).truncate()).on_hover_text(&file.label);
                            });
                        });
                    });
                    // Then the controls, Find taking what is left; in a pane too narrow
                    // for that, Find gets a row of its own instead of covering Syntax.
                    let mut find_below = false;
                    ui.horizontal(|ui| {
                        ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                            toggles(ui, &mut tab.diff_tools, file, !words_in_menu, widgets);
                            ui.with_layout(Layout::left_to_right(Align::Center), |ui| {
                                layout_toggle(ui, &mut tab.split_diff, split_label, widgets);
                                let width = ui.available_width();
                                if width >= FIND_LEAST {
                                    find_field(ui, &mut tab.diff_tools, width, widgets);
                                } else {
                                    find_below = true;
                                }
                            });
                        });
                    });
                    if find_below {
                        ui.horizontal(|ui| {
                            let width = ui.available_width();
                            find_field(ui, &mut tab.diff_tools, width, widgets);
                        });
                    }
                }
                // Selecting lines: its own row, so the controls above keep their places.
                if let Some(review) = &patch.review {
                    ui.horizontal_wrapped(|ui| {
                        let label = match (review.staged(), narrow) {
                            (true, true) => tr("Unstage"),
                            (true, false) => tr("Unstage selected"),
                            (false, true) => tr("Stage"),
                            (false, false) => tr("Stage selected"),
                        };
                        let r = ui.add_enabled(
                            selectable && !patch.selected.is_empty(),
                            Button::new(format!("{label} ({})", patch.selected.len())),
                        );
                        widgets.insert("diff-apply-selection".into(), (&r).into());
                        if r.clicked() {
                            action = Some(Intent::Execute(
                                tab.id,
                                Action::ApplyReview(
                                    review.clone(),
                                    patch.selected.iter().copied().collect(),
                                ),
                            ));
                        }
                        if !review.staged() && review.supports_worktree_selection() {
                            let r=ui.add_enabled(selectable&&!patch.selected.is_empty(),Button::new(tr("Stash selected")));
                            widgets.insert("diff-stash-selection".into(),(&r).into());
                            if r.clicked(){action=Some(Intent::Dialog(DialogKind::Patch(crate::patches::Mode::Stash(review.clone(),patch.selected.iter().copied().collect()))));}
                            let r = ui.add_enabled(
                                selectable && !patch.selected.is_empty(),
                                Button::new(if narrow { tr("Discard") } else { tr("Discard selected") }),
                            );
                            widgets.insert("diff-discard-selection".into(), (&r).into());
                            if r.clicked() {
                                action = Some(Intent::Dialog(DialogKind::Patch(
                                    crate::patches::Mode::Discard(
                                        review.clone(),
                                        patch.selected.iter().copied().collect(),
                                    ),
                                )));
                            }
                        }
                        // Only where it fits: wrapped, it would push the patch down a line.
                        let tip = tr("Click lines or a hunk to select.");
                        // What is left on this line; available_width() is the whole row here.
                        let fits = ui.available_size_before_wrap().x
                            >= ui.painter().layout_no_wrap(tip.into(), TextStyle::Small.resolve(ui.style()), TEXT()).size().x;
                        if selectable && fits {
                            ui.small(tip);
                        }
                    });
                }
                if ui.input_mut(|i| i.consume_key(Modifiers::SHIFT, Key::F3)) {
                    tab.diff_tools.navigate(false);
                } else if ui.input_mut(|i| i.consume_key(Modifiers::NONE, Key::F3)) {
                    tab.diff_tools.navigate(true);
                }
                tab.diff_tools.update(file, ui.ctx());
                if tab.diff_tools.syntax && file.syntax_limited {
                    ui.small(tr("Syntax limit reached; remaining lines use plain colors."));
                }
                if tab.diff_tools.word_highlights.limited {
                    ui.small(tr("Word detail limit reached; remaining changes use line highlights."));
                }
                if let Some(error) = &tab.diff_tools.word_error {
                    ui.colored_label(AMBER(), error);
                }
                if let Some(error) = &tab.diff_tools.error {
                    ui.colored_label(AMBER(), error);
                }
                if tab.diff_tools.running() {
                    let r = ui.button(tr("Stop search"));
                    widgets.insert("diff-search-cancel".into(), (&r).into());
                    if r.clicked() {
                        tab.diff_tools.cancel();
                        tab.diff_tools.error =
                            Some(tr("Search cancelled. Change the query to search again.").into());
                    }
                }
            });
            ui.add_space(4.0);
            let header = tab.split_diff.then(|| {
                ui.allocate_exact_size(vec2(ui.available_width(), 18.0), Sense::hover())
                    .0
            });
            ui.spacing_mut().item_spacing.y = 0.0;
            let count = if tab.split_diff {
                file.split.len()
            } else {
                file.visible.len()
            };
            let mode = usize::from(tab.split_diff);
            let jump = if std::mem::take(&mut tab.diff_tools.jump) {
                tab.diff_tools
                    .hits
                    .get(tab.diff_tools.current)
                    .and_then(|hit| {
                        if tab.split_diff {
                            file.split
                                .iter()
                                .position(|(a, b)| *a == Some(hit.line) || *b == Some(hit.line))
                        } else {
                            file.visible.iter().position(|i| *i == hit.line)
                        }
                    })
            } else {
                None
            };
            let mut area = ScrollArea::both().id_salt((
                "patch-content",
                tab.id,
                tab.patch_file,
                tab.split_diff,
            ));
            let row_height = tab.diff_tools.row_height();
            // egui 0.37 no longer lets a scroll area's stored offset be written, so a
            // position chosen on the overview waits here for the next frame.
            let overview_target = Id::unique(("diff-overview-target", tab.id, tab.patch_file, tab.split_diff));
            let pending = ui.data_mut(|d| d.remove_temp::<f32>(overview_target));
            if let Some(row) = jump {
                area = area.vertical_scroll_offset(row as f32 * row_height);
            } else if let Some(offset) = pending {
                area = area.vertical_scroll_offset(offset);
            }
            let available = ui.available_size();
            let mut rail = Rect::NOTHING;
            let scroll = ui.horizontal_top(|ui| {
                ui.spacing_mut().item_spacing.x = 4.0;
                let scroll = ui.allocate_ui_with_layout(
                    vec2((available.x - crate::overview::WIDTH - 4.0).max(40.0), available.y),
                    Layout::top_down(Align::Min), |ui| area
                .id_salt(("patch-content", tab.id, tab.patch_file, tab.split_diff))
                .auto_shrink([false, false])
                .show_rows(ui, row_height, count, |ui, range| {
                    let mut measured_width = file.widths[mode];
                    let min_width = file.widths[mode];
                    ui.set_min_width(min_width.max(ui.available_width()));
                    for row in range {
                        let (rect, _) = ui
                            .allocate_exact_size(vec2(ui.available_width(), row_height), Sense::hover());
                        if tab.split_diff {
                            let (old, new) = file.split[row];
                            if old == new
                                && old.is_some_and(|i| {
                                    matches!(file.lines[i].kind, Kind::Hunk | Kind::Header)
                                })
                            {
                                let width = draw(
                                    ui,
                                    rect,
                                    &file.lines[old.unwrap()],
                                    None,
                                    file,
                                    &mut patch.selected,
                                    selectable,
                                    widgets,
                                    &mut tab.diff_tools,
                                );
                                measured_width = measured_width.max(width);
                            } else {
                                let middle = rect.center().x;
                                let left =
                                    Rect::from_min_max(rect.min, pos2(middle, rect.bottom()));
                                let right = Rect::from_min_max(pos2(middle, rect.top()), rect.max);
                                if let Some(i) = old {
                                    let width = draw(
                                        ui,
                                        left,
                                        &file.lines[i],
                                        Some(false),
                                        file,
                                        &mut patch.selected,
                                        selectable,
                                        widgets,
                                        &mut tab.diff_tools,
                                    );
                                    measured_width = measured_width.max(width * 2.0);
                                }
                                if let Some(i) = new {
                                    let width = draw(
                                        ui,
                                        right,
                                        &file.lines[i],
                                        Some(true),
                                        file,
                                        &mut patch.selected,
                                        selectable,
                                        widgets,
                                        &mut tab.diff_tools,
                                    );
                                    measured_width = measured_width.max(width * 2.0);
                                }
                                ui.painter().vline(
                                    middle,
                                    rect.y_range(),
                                    Stroke::new(1.0, BORDER()),
                                );
                            }
                        } else {
                            let width = draw(
                                ui,
                                rect,
                                &file.lines[file.visible[row]],
                                None,
                                file,
                                &mut patch.selected,
                                selectable,
                                widgets,
                                &mut tab.diff_tools,
                            );
                            measured_width = measured_width.max(width);
                        }
                    }
                    if measured_width > file.widths[mode] {
                        // Fallback glyphs are not one ASCII cell wide. Use the
                        // layouts already drawn for visible rows, not a full
                        // patch scan on each frame. The next frame grows the
                        // horizontal scroll range to include the complete text.
                        file.widths[mode] = measured_width;
                        ui.ctx().request_repaint();
                    }
                })).inner;
                rail = ui.allocate_exact_size(vec2(crate::overview::WIDTH, scroll.inner_rect.height()), Sense::hover()).0;
                scroll
            }).inner;
            let view = crate::overview::View {
                offset: scroll.state.clamped_offset().y,
                extent: scroll.content_size.y,
                viewport: scroll.inner_rect.height(),
            };
            tab.diff_tools.overview = crate::overview::Probe::new(&file.overview[mode], view);
            if let Some(o) = crate::overview::show(ui, rail,
                Id::unique(("diff-overview", tab.id, file.id, mode)), &file.overview[mode], view,
                tr("Loaded diff: green added, red removed. Click or drag to scroll. Focus here for arrows, Page Up/Down, Home/End.")) {
                crate::pages::control(widgets, "diff-overview", &o.response, ui.clip_rect());
                if let Some(target) = o.target {
                    ui.data_mut(|d| d.insert_temp(overview_target, target));
                    ui.ctx().request_repaint();
                }
            }
            if let Some(header) = header {
                // Match the actual scrolling columns, rather than the viewport
                // midpoint, when wide glyphs/lines extend beyond the viewport.
                let left = scroll.inner_rect.left() - scroll.state.unclamped_offset().x;
                let middle = left + scroll.content_size.x / 2.0;
                let painter = ui
                    .painter()
                    .with_clip_rect(header.intersect(ui.clip_rect()));
                for (x, label) in [(left, tr("Before")), (middle, tr("After"))] {
                    painter.text(
                        pos2(x, header.center().y),
                        Align2::LEFT_CENTER,
                        label,
                        FontId::proportional(12.0),
                        TEXT(),
                    );
                }
            }
        });
    action
}

#[allow(clippy::too_many_arguments)]
fn draw(
    ui: &mut Ui,
    rect: Rect,
    line: &Line,
    side: Option<bool>,
    file: &FilePatch,
    selected: &mut BTreeSet<usize>,
    selectable: bool,
    widgets: &mut HashMap<String, UiControl>,
    tools: &mut crate::diff_tools::State,
) -> f32 {
    let changed = matches!(line.kind, Kind::Added | Kind::Removed);
    let hunk = line.kind == Kind::Hunk;
    let start = file
        .lines
        .partition_point(|l| l.raw_index <= line.raw_index);
    let hunk_lines = || {
        file.lines[start..]
            .iter()
            .take_while(|l| l.kind != Kind::Hunk)
            .filter(|l| matches!(l.kind, Kind::Added | Kind::Removed))
            .map(|l| l.raw_index)
    };
    let checked = if hunk {
        hunk_lines().all(|i| selected.contains(&i))
    } else {
        selected.contains(&line.raw_index)
    };
    let (fill, color) = match line.kind {
        Kind::Added => (ADDED_ROW(), GREEN()),
        Kind::Removed => (REMOVED_ROW(), TEXT()),
        Kind::Hunk => (VIEW_RAISED(), MUTED()),
        _ => (VIEW_PANEL(), TEXT()),
    };
    let mut hovered = false;
    if selectable && (changed || hunk) {
        let key = format!(
            "diff-{}-{}",
            if hunk { "hunk" } else { "line" },
            line.raw_index
        );
        let r = ui.interact(rect, ui.scope_id().with(&key), Sense::click());
        let visible = r.interact_rect.intersect(ui.clip_rect());
        if visible.is_positive() {
            widgets.insert(
                key,
                UiControl {
                    rect: visible,
                    enabled: r.enabled(),
                },
            );
        }
        hovered = r.hovered();
        if r.clicked() {
            if hunk {
                for i in hunk_lines() {
                    if checked {
                        selected.remove(&i);
                    } else {
                        selected.insert(i);
                    }
                }
            } else if checked {
                selected.remove(&line.raw_index);
            } else {
                selected.insert(line.raw_index);
            }
        }
        r.on_hover_text(if hunk {
            tr("Select or clear every change in this hunk")
        } else {
            tr("Select or clear this changed line")
        });
    }
    let painter = ui.painter().with_clip_rect(rect.intersect(ui.clip_rect()));
    painter.rect_filled(
        rect,
        0.0,
        if checked {
            SELECTED()
        } else if hovered {
            RAISED()
        } else {
            fill
        },
    );
    let gutter = if side.is_some() { 80.0 } else { 125.0 };
    if selectable && (changed || hunk) {
        let box_rect =
            Rect::from_center_size(pos2(rect.left() + 12.0, rect.center().y), vec2(9.0, 9.0));
        painter.rect_stroke(box_rect, 1.0, Stroke::new(1.0, BLUE()), StrokeKind::Inside);
        if checked {
            painter.line_segment(
                [
                    box_rect.left_center() + vec2(1.0, 0.0),
                    box_rect.center_bottom() - vec2(4.0, 2.0),
                ],
                Stroke::new(1.3, BLUE()),
            );
            painter.line_segment(
                [
                    box_rect.center_bottom() - vec2(4.0, 2.0),
                    box_rect.right_top() + vec2(-1.0, 2.0),
                ],
                Stroke::new(1.3, BLUE()),
            );
        }
    }
    if !hunk {
        if side != Some(true) {
            painter.text(
                pos2(rect.left() + 60.0, rect.center().y),
                Align2::RIGHT_CENTER,
                line.old.map_or_else(String::new, |n| n.to_string()),
                FontId::monospace(12.0),
                MUTED(),
            );
        }
        if side != Some(false) {
            painter.text(
                pos2(
                    rect.left() + if side.is_some() { 60.0 } else { 104.0 },
                    rect.center().y,
                ),
                Align2::RIGHT_CENTER,
                line.new.map_or_else(String::new, |n| n.to_string()),
                FontId::monospace(12.0),
                MUTED(),
            );
        }
    }
    let index = file.lines.partition_point(|l| l.raw_index < line.raw_index);
    let job = tools.cached_layout(file, index, color);
    let inset = if hunk { 28.0 } else { gutter };
    let left = rect.left() + inset;
    let (galley, offset, width) = ui.fonts_mut(|fonts| {
        if job.text.len() > 256 && job.text.bytes().all(|b| (b' '..=b'~').contains(&b)) {
            let advance = fonts.glyph_width(&job.sections[0].format.font_id, 'M');
            if advance > 0.0 {
                let (visible, offset) = visible_columns(&job, left, painter.clip_rect(), advance);
                return (fonts.layout_job(visible), offset, job.text.len() as f32 * advance);
            }
        }
        let galley = fonts.layout_job((*job).clone());
        let width = galley.size().x;
        (galley, 0.0, width)
    });
    painter.galley(pos2(left + offset, rect.center().y - galley.size().y / 2.0), galley, color);
    width + inset + 8.0
}

/// Printable ASCII in Rocket's monospace font occupies one cell per byte.
/// Keep an extra cell at both edges for rounding and glyph overhang. Tabs,
/// fallback fonts and bidirectional text need the original whole-line shaping.
fn visible_columns(job: &text::LayoutJob, left: f32, clip: Rect, advance: f32) -> (text::LayoutJob, f32) {
    let start = (((clip.left() - left) / advance).floor() as usize).saturating_sub(1).min(job.text.len());
    let end = (((clip.right() - left) / advance).ceil() as usize).saturating_add(1).min(job.text.len());
    let mut visible = text::LayoutJob::default();
    let first = job.sections.partition_point(|s| s.byte_range.end.0 <= start);
    for section in &job.sections[first..] {
        let from = section.byte_range.start.0.max(start);
        if from >= end {
            break;
        }
        let to = section.byte_range.end.0.min(end);
        visible.append(&job.text[from..to], 0.0, section.format.clone());
    }
    (visible, start as f32 * advance)
}

/// The sample Preferences → General draws, in Rust so that it shows syntax colours.
const SAMPLE: &str = "diff --git a/src/greeter.rs b/src/greeter.rs
--- a/src/greeter.rs
+++ b/src/greeter.rs
@@ -18,5 +18,6 @@ impl Greeter
     fn greet(&self, name: &str) -> String {
-        let text = format!(\"Hello {name}\");
+        let word = self.word.trim();
+        let text = format!(\"{word} {name}\");
         text.to_uppercase()
     }
";

/// Preferences → General: a small diff drawn by the rows every diff uses, so the
/// options look exactly as they will.
pub(crate) struct Preview {
    file: FilePatch,
    tools: crate::diff_tools::State,
    selected: BTreeSet<usize>,
}
impl Default for Preview {
    fn default() -> Self {
        let mut patch = crate::diff::Patch::parse(SAMPLE.as_bytes());
        Self {
            file: patch.files.remove(0),
            tools: Default::default(),
            selected: BTreeSet::new(),
        }
    }
}
impl Preview {
    pub(crate) fn show(&mut self, ui: &mut Ui, marks: bool, font: u8, syntax: bool) {
        self.tools.marks = marks;
        self.tools.font = font;
        self.tools.syntax = syntax;
        self.tools.poll();
        self.tools.update(&self.file, ui.ctx());
        // Sized for the largest font, so the options below don't move as it changes.
        let largest = crate::general::DIFF_FONTS[crate::general::DIFF_FONTS.len() - 1];
        let height = self.file.visible.len() as f32 * crate::general::diff_row_height(largest) + 2.0;
        let (outer, _) = ui.allocate_exact_size(vec2(ui.available_width(), height), Sense::hover());
        ui.painter().rect_filled(outer, 4.0, VIEW_PANEL());
        let mut rows = ui.new_child(
            UiBuilder::new()
                .max_rect(outer.shrink(1.0))
                .layout(Layout::top_down(Align::Min)),
        );
        rows.spacing_mut().item_spacing.y = 0.0;
        let row_height = self.tools.row_height();
        let width = rows.available_width();
        let mut widgets = HashMap::new();
        for i in self.file.visible.iter().copied() {
            let (rect, _) = rows.allocate_exact_size(vec2(width, row_height), Sense::hover());
            draw(&mut rows, rect, &self.file.lines[i], None, &self.file, &mut self.selected, false, &mut widgets, &mut self.tools);
        }
        ui.painter().rect_stroke(outer, 4.0, Stroke::new(1.0, HAIRLINE()), StrokeKind::Inside);
    }
}

/// Diff header: a full-width surface strip above the code, closed by a hairline.
fn header_strip(ui: &mut Ui, content: impl FnOnce(&mut Ui)) {
    let response = Frame::new()
        .fill(VIEW_PANEL())
        .inner_margin(Margin::symmetric(12, 6))
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            content(ui);
        })
        .response;
    ui.painter().hline(
        response.rect.x_range(),
        response.rect.bottom() - 0.5,
        Stroke::new(1.0, HAIRLINE()),
    );
}

/// Unified | Side by side (Split in a narrow pane), one segmented control.
fn layout_toggle(ui: &mut Ui, split: &mut bool, split_label: &str, widgets: &mut HashMap<String, UiControl>) {
    let responses = crate::pages::segments(ui, &[(tr("Unified"), !*split), (split_label, *split)]);
    for ((value, key), r) in [(false, "diff-unified"), (true, "diff-split")].into_iter().zip(&responses) {
        widgets.insert(key.into(), r.into());
        if r.clicked() {
            *split = value;
        }
    }
}

/// The narrowest Find beside other controls: its icon, ↑ ↓ and × with a few letters
/// between them. Narrower panes give Find a row of its own.
const FIND_LEAST: f32 = 120.0;

/// Find in this diff: a field with its match count, ↑ ↓ and × inside it. Ctrl+F
/// focuses it; F3 and Shift+F3 move between matches. MCP: `diff-find` is the field,
/// `diff-search` its text.
fn find_field(
    ui: &mut Ui,
    tools: &mut crate::diff_tools::State,
    width: f32,
    widgets: &mut HashMap<String, UiControl>,
) {
    let (rect, field) = ui.allocate_exact_size(vec2(width, CONTROL), Sense::click());
    widgets.insert("diff-find".into(), (&field).into());
    // The frame goes under the text and buttons, in the colour of the focus known after them.
    let back = ui.painter().add(Shape::Noop);
    let inner = Rect::from_min_max(pos2(rect.left() + 26.0, rect.top()), pos2(rect.right() - 4.0, rect.bottom()));
    // Right to left inside: ×, ↓, ↑, then the count.
    let mut right = ui.new_child(UiBuilder::new().max_rect(inner).layout(Layout::right_to_left(Align::Center)));
    right.spacing_mut().item_spacing.x = 2.0;
    right.spacing_mut().interact_size.y = 20.0;
    if !tools.query.is_empty() {
        let r = mini(&mut right, Icon::Close, true, tr("Clear search"));
        widgets.insert("diff-search-clear".into(), (&r).into());
        if r.clicked() {
            tools.query.clear();
        }
    }
    for (forward, image, key, tip) in [
        (true, Icon::Chevron, "diff-search-next", tr("Next match (F3)")),
        (false, Icon::ChevronUp, "diff-search-prev", tr("Previous match (Shift+F3)")),
    ] {
        let r = mini(&mut right, image, !tools.hits.is_empty(), tip);
        widgets.insert(key.into(), (&r).into());
        if r.clicked() {
            tools.navigate(forward);
        }
    }
    if !tools.query.is_empty() {
        let count = if tools.running() {
            tr("Searching…").into()
        } else if tools.hits.is_empty() {
            tr("No matches").into()
        } else {
            format!("{} / {}{}", tools.current + 1, tools.hits.len(), if tools.limited { tr("+ (limit)") } else { "" })
        };
        let count = RichText::new(count).size(11.5).color(FAINT());
        let wide = right
            .painter()
            .layout_no_wrap(count.text().to_owned(), FontId::proportional(11.5), FAINT())
            .size()
            .x;
        // The count goes first when room runs out, so the text keeps a few letters.
        if right.available_width() - wide - 4.0 >= 40.0 {
            right.add_space(4.0);
            right.label(count);
        }
    }
    let rest = right.available_rect_before_wrap();
    let text_rect = Rect::from_min_max(inner.min, pos2(rest.right().max(inner.left()), inner.bottom()));
    let mut text = ui.new_child(UiBuilder::new().max_rect(text_rect).layout(Layout::left_to_right(Align::Center)));
    // The short hint where the long one would be cut.
    let hint = if text_rect.width() >= 120.0 { tr("Find in this diff") } else { tr("Find") };
    let r = text.add(
        TextEdit::singleline(&mut tools.query)
            .frame(Frame::NONE)
            .margin(Margin::ZERO)
            .hint_text(hint)
            .char_limit(512)
            .desired_width(text_rect.width()),
    );
    widgets.insert("diff-search".into(), (&r).into());
    if field.clicked()
        || (!ui.ctx().egui_wants_keyboard_input() && ui.input_mut(|i| i.consume_key(crate::shortcuts::primary_modifiers(), Key::F)))
    {
        r.request_focus();
    }
    let visuals = ui.visuals();
    let stroke = if r.has_focus() {
        visuals.selection.stroke
    } else if field.hovered() || r.hovered() {
        visuals.widgets.hovered.bg_stroke
    } else {
        visuals.widgets.inactive.bg_stroke
    };
    let corner = visuals.widgets.inactive.corner_radius;
    let fill = visuals.text_edit_bg_color();
    ui.painter().set(back, Shape::Rect(epaint::RectShape::new(rect, corner, fill, stroke, StrokeKind::Inside)));
    icon(
        ui.painter(),
        Rect::from_center_size(pos2(rect.left() + 14.0, rect.center().y), vec2(13.0, 13.0)),
        Icon::Search,
        FAINT(),
    );
}

/// A 20 px icon button inside a field.
fn mini(ui: &mut Ui, image: Icon, enabled: bool, tip: &str) -> Response {
    let r = ui.add_enabled(enabled, Button::new("").frame(false).min_size(vec2(20.0, 20.0))).on_hover_text(tip);
    if enabled && (r.hovered() || r.has_focus()) {
        ui.painter().rect_filled(r.rect, 4.0, HOVER());
    }
    let color = if !enabled { FAINT().gamma_multiply(0.6) } else if r.hovered() { TEXT() } else { MUTED() };
    icon(ui.painter(), Rect::from_center_size(r.rect.center(), vec2(12.0, 12.0)), image, color);
    r.widget_info(|| WidgetInfo::labeled(Role::Button, enabled, tip));
    r
}

/// Syntax, then Words when `words` (otherwise it is in the ··· menu), in reading order
/// whichever way `ui` lays out.
fn toggles(
    ui: &mut Ui,
    tools: &mut crate::diff_tools::State,
    file: &FilePatch,
    words: bool,
    widgets: &mut HashMap<String, UiControl>,
) {
    let reversed = ui.layout().prefer_right_to_left();
    if reversed && words {
        words_toggle(ui, tools, widgets);
    }
    let r = ui
        .add(checkbox(&mut tools.syntax, tr("Syntax")))
        .on_hover_text(format!("{} · {}{}",
            file.syntax_language.unwrap_or(tr("Plain text")),
            tr("lexical colors from available diff context."),
            if file.syntax_limited { format!(" {}", tr("Highlighting limit reached; remaining lines use plain colors.")) } else { String::new() }));
    widgets.insert("diff-syntax".into(), (&r).into());
    if !reversed && words {
        words_toggle(ui, tools, widgets);
    }
}

/// Word highlights, or while they load, a button that stops them.
fn words_toggle(ui: &mut Ui, tools: &mut crate::diff_tools::State, widgets: &mut HashMap<String, UiControl>) {
    if tools.words_running() {
        // Reuse the toggle's place so background work cannot push the patch out of a
        // short pane while its highlights load.
        let r = ui.button(tr("Words ×")).on_hover_text(tr("Stop word highlights"));
        widgets.insert("diff-words-cancel".into(), (&r).into());
        if r.clicked() {
            tools.stop_words();
        }
    } else {
        let r = ui
            .add(checkbox(&mut tools.words, tr("Words")))
            .on_hover_text(tr("Highlight changed words within paired lines"));
        widgets.insert("diff-words".into(), (&r).into());
    }
}

/// The file's ··· menu: external tools, and in a narrow pane the Words toggle.
fn external_menu(
    ui: &mut Ui,
    editor: bool,
    words: Option<&mut crate::diff_tools::State>,
    widgets: &mut HashMap<String, UiControl>,
) -> Option<Intent> {
    let mut action = None;
    let menu = ui.menu_button("⋯", |ui| {
        for (id, label, kind, enabled) in [
            (
                "diff-external",
                tr("Open external diff"),
                rocket_git::ExternalToolKind::Diff,
                true,
            ),
            (
                "diff-editor",
                tr("Open working file in editor"),
                rocket_git::ExternalToolKind::Editor,
                editor,
            ),
        ] {
            let r = ui.add_enabled(enabled, Button::new(label));
            widgets.insert(id.into(), (&r).into());
            if r.clicked() {
                action = Some(Intent::Tool(crate::external_tools::ToolIntent::Prepare(
                    kind,
                )));
                ui.close();
            }
        }
        if let Some(tools) = words {
            ui.separator();
            words_toggle(ui, tools, widgets);
        }
    });
    widgets.insert("diff-tools-menu".into(), (&menu.response).into());
    action
}

#[cfg(test)]
mod performance_tests {
    use super::*;

    fn large_tab() -> Tab {
        let mut tab = Tab::new("render-fixture".into(), None);
        tab.diff_tools.words = false;
        let mut bytes = String::new();
        for n in 0..1000 {
            bytes.push_str(&format!("diff --git a/file{n}.rs b/file{n}.rs\n--- a/file{n}.rs\n+++ b/file{n}.rs\n@@ -1 +1 @@\n-fn old() {{}}\n+fn changed() {{ println!(\"你好\"); }}\n"));
        }
        tab.patch = Some(crate::diff::Patch::parse(bytes.as_bytes()));
        tab
    }

    fn frame(ctx: &Context, tab: &mut Tab, size: Vec2, events: Vec<Event>) -> HashMap<String, UiControl> {
        let mut widgets = HashMap::new();
        let mut output = ctx.run_ui(RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)),
            events,
            ..Default::default()
        }, |ui| { patch_view(ui, tab, true, false, &mut widgets); });
        output.textures_delta.clear();
        widgets
    }

    #[test]
    fn wide_rows_draw_visible_columns_and_preserve_highlights_and_scroll_width() {
        let ctx = Context::default();
        crate::style::install(&ctx);
        let text = format!("+BEGIN{}MATCH{}END", "a".repeat(4000), "b".repeat(3900));
        let patch = crate::diff::Patch::parse(format!("@@ -0,0 +1 @@\n{text}\n").as_bytes());
        let file = &patch.files[0];
        let line = &file.lines[1];
        let mut tools = crate::diff_tools::State::default();
        let at = text.find("MATCH").unwrap();
        tools.hits.push(crate::diff_tools::Hit { line: 1, start: at, end: at + 5 });
        for (column, expected) in [(0, "+BEGIN"), (at - 2, "MATCH"), (text.len() - 14, "END")] {
            let mut output = ctx.run_ui(RawInput::default(), |ui| {
                let job = tools.cached_layout(file, 1, GREEN());
                let full = ui.fonts_mut(|f| f.layout_job((*job).clone()));
                let left = 20.0 - full.rows[0].glyphs[column].pos.x;
                ui.set_clip_rect(Rect::from_min_size(pos2(20.0, 0.0), vec2(300.0, 50.0)));
                let rect = Rect::from_min_size(pos2(left - 125.0, 10.0), vec2(full.size().x + 140.0, 22.0));
                let width = draw(ui, rect, line, None, file, &mut BTreeSet::new(), false,
                    &mut HashMap::new(), &mut tools);
                assert!((width - 133.0 - full.size().x).abs() < 8.0, "scroll width {width} vs {:?}", full.size());
            });
            let shown = output.shapes.iter().find_map(|s| match &s.shape {
                Shape::Text(t) if t.galley.text().contains(expected) => Some(&t.galley.job),
                _ => None,
            }).expect("requested part of the diff line is drawn");
            assert!(shown.text.len() < 64, "offscreen characters must not be shaped");
            if expected == "MATCH" {
                assert!(shown.sections.iter().any(|s| s.format.background == MATCH()
                    && &shown.text[s.byte_range.start.0..s.byte_range.end.0] == "MATCH"));
            }
            output.textures_delta.clear();
        }
        assert_eq!(line.text, text);
    }

    #[test]
    fn virtual_file_list_keeps_last_file_reachable_and_selectable() {
        for size in [vec2(1280.0, 800.0), vec2(780.0, 620.0)] {
            let ctx = Context::default();
            let mut tab = large_tab();
            let mut widgets = frame(&ctx, &mut tab, size, vec![]);
            assert!(widgets.contains_key("patch-file-0"));
            assert!(!widgets.contains_key("patch-file-999"));
            let pos = widgets["patch-file-0"].rect.center();
            for _ in 0..60 {
                widgets = frame(&ctx, &mut tab, size, vec![
                    Event::PointerMoved(pos),
                    Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, -2000.0), modifiers: Modifiers::NONE, phase: TouchPhase::Move, source: MouseWheelSource::Unknown },
                ]);
                if widgets.contains_key("patch-file-999") { break; }
            }
            let last = widgets.get("patch-file-999").expect("last file remains reachable by scrolling").rect.center();
            for pressed in [true, false] {
                frame(&ctx, &mut tab, size, vec![Event::PointerMoved(last), Event::PointerButton { pos: last, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
            assert_eq!(tab.patch_file, 999);
            assert_eq!(tab.patch.as_ref().unwrap().files.len(), 1000);
            tab.split_diff = true;
            frame(&ctx, &mut tab, size, vec![]);
            assert_eq!(tab.patch_file, 999);
        }
    }

    #[test]
    fn virtual_file_list_keeps_keyboard_navigation_across_offscreen_rows() {
        for size in [vec2(1280.0, 800.0), vec2(780.0, 620.0)] {
            let ctx = Context::default();
            // As in the app. egui 0.37's own default lets a list run past its end and
            // spring back, which would carry the jump to the first row away again;
            // Rocket's style turns that off.
            crate::style::install(&ctx);
            let mut tab = large_tab();
            let widgets = frame(&ctx, &mut tab, size, vec![]);
            let first = widgets["patch-file-0"].rect.center();
            for pressed in [true, false] {
                frame(&ctx, &mut tab, size, vec![Event::PointerMoved(first), Event::PointerButton { pos: first, button: PointerButton::Primary, pressed, modifiers: Modifiers::NONE }]);
            }
            for (key, expected) in [(Key::End, 999), (Key::ArrowUp, 998), (Key::ArrowDown, 999), (Key::Home, 0), (Key::ArrowDown, 1)] {
                frame(&ctx, &mut tab, size, vec![Event::Key { key, physical_key: None, pressed: true, repeat: false, modifiers: Modifiers::NONE }]);
                let widgets = frame(&ctx, &mut tab, size, vec![Event::Key { key, physical_key: None, pressed: false, repeat: false, modifiers: Modifiers::NONE }]);
                assert_eq!(tab.patch_file, expected, "{key:?}");
                assert!(widgets.contains_key(&format!("patch-file-{expected}")));
                assert!(ctx.memory(|memory| memory.focused().is_some()));
            }
        }
    }

    #[test]
    #[ignore = "manual before/after timing probe"]
    fn measure_large_diff_frames() {
        let ctx = Context::default();
        let mut tab = large_tab();
        let mut times = Vec::new();
        for iteration in 0..30 {
            let started = std::time::Instant::now();
            frame(&ctx, &mut tab, vec2(1280.0, 800.0), vec![]);
            if iteration >= 5 { times.push(started.elapsed().as_micros()); }
        }
        times.sort_unstable();
        println!("large_diff_frame_median_us={}", times[times.len()/2]);
    }

    /// The patch of one Rust file with `lines` rows of about `width` characters:
    /// three context rows, then one row changed.
    fn one_file_diff(lines: usize, width: usize) -> String {
        let mut text = format!(
            "diff --git a/src/big.rs b/src/big.rs\n--- a/src/big.rs\n+++ b/src/big.rs\n@@ -1,{0} +1,{0} @@\n",
            lines / 5 * 4
        );
        for n in 0..lines {
            let (mark, name) = match n % 5 {
                3 => ('-', "old"),
                4 => ('+', "new"),
                _ => (' ', "kept"),
            };
            let mut row = format!("{mark}    let {name}_{n} = compute(\"value {n}\", {n} + 1); // row {n}");
            while row.len() < width {
                row.push_str(&format!(" call({n}, \"text\");"));
            }
            text.push_str(&row);
            text.push('\n');
        }
        text
    }

    /// One frame of the diff view: the interface pass and turning its shapes into
    /// triangles.
    fn timed_frame(ctx: &Context, tab: &mut Tab, events: Vec<Event>) -> u128 {
        let started = std::time::Instant::now();
        let mut widgets = HashMap::new();
        let mut output = ctx.run_ui(RawInput {
            screen_rect: Some(Rect::from_min_size(Pos2::ZERO, vec2(1480.0, 920.0))),
            events,
            ..Default::default()
        }, |ui| { patch_view(ui, tab, true, false, &mut widgets); });
        output.textures_delta.clear();
        std::hint::black_box(ctx.tessellate(output.shapes, output.pixels_per_point));
        started.elapsed().as_micros()
    }

    #[test]
    #[ignore = "manual before/after timing probe"]
    fn measure_one_file_diff_frames() {
        for (label, lines, width, split) in [
            ("diff_2000_lines", 2_000, 60, false),
            ("diff_49990_lines", 49_990, 60, false),
            ("diff_49990_lines_split", 49_990, 60, true),
            ("diff_2000_lines_of_8000_characters", 2_000, 8_000, false),
        ] {
            let text = one_file_diff(lines, width);
            let started = std::time::Instant::now();
            let patch = crate::diff::Patch::parse(text.as_bytes());
            let parse = started.elapsed().as_millis();
            let (limited, syntax) = (patch.limited, patch.files[0].syntax_language);
            let ctx = Context::default();
            let mut tab = Tab::new("render-fixture".into(), None);
            tab.diff_tools.words = false;
            tab.split_diff = split;
            tab.patch = Some(patch);
            let median = |times: &mut Vec<u128>| {
                times.sort_unstable();
                times[times.len() / 2]
            };
            let mut idle: Vec<u128> = (0..9).map(|_| timed_frame(&ctx, &mut tab, vec![])).skip(2).collect();
            // A wheel notch of about three rows a frame, then a whole window a frame.
            let scroll = |tab: &mut Tab, step: f32| -> (u128, u128) {
                let mut times: Vec<u128> = (0..40)
                    .map(|_| {
                        timed_frame(&ctx, tab, vec![
                            Event::PointerMoved(pos2(900.0, 450.0)),
                            Event::MouseWheel { unit: MouseWheelUnit::Point, delta: vec2(0.0, -step), modifiers: Modifiers::NONE, phase: TouchPhase::Move, source: MouseWheelSource::Unknown },
                        ])
                    })
                    .collect();
                let slowest = *times.iter().max().unwrap();
                (median(&mut times), slowest)
            };
            let (notch, notch_slowest) = scroll(&mut tab, 60.0);
            let (page, page_slowest) = scroll(&mut tab, 900.0);
            println!(
                "{label} megabytes={:.1} parse_ms={parse} idle_frame_us={} notch_scroll_median_us={notch} notch_scroll_max_us={notch_slowest} page_scroll_median_us={page} page_scroll_max_us={page_slowest} limited={limited} syntax={syntax:?}",
                text.len() as f64 / 1_048_576.0,
                median(&mut idle),
            );
        }
    }
}

#[cfg(test)]
mod header_tests {
    use super::*;

    fn tab() -> Tab {
        tab_for("net/src/retry.rs")
    }

    fn tab_for(path: &str) -> Tab {
        let mut tab = Tab::new("header-fixture".into(), None);
        // Word highlights would load in the background and show their Stop button.
        tab.diff_tools.words = false;
        let bytes = format!("diff --git a/{path} b/{path}\n--- a/{path}\n+++ b/{path}\n@@ -1 +1 @@\n-fn old() {{}}\n+fn backoff() {{}}\n");
        tab.patch = Some(crate::diff::Patch::parse(bytes.as_bytes()));
        tab
    }

    #[test]
    fn a_very_short_or_very_long_file_name_still_fits_the_one_row() {
        let long = format!("{}/retry.rs", "deeply/nested/folder".repeat(12));
        for path in ["a", long.as_str()] {
            let ctx = Context::default();
            let mut tab = tab_for(path);
            let size = vec2(800.0, 300.0);
            frame(&ctx, &mut tab, size);
            let widgets = frame(&ctx, &mut tab, size);
            assert!(same_row(&widgets, "diff-unified", "diff-words"), "{path}: one row");
            assert!(widgets["diff-find"].rect.width() >= 200.0, "{path}: Find keeps its least width");
            assert!(widgets["diff-words"].rect.right() <= size.x - 12.0 + 0.5, "{path}: the path gives way");
        }
    }

    /// The header alone: no file list, so the pane is the window's width.
    fn frame(ctx: &Context, tab: &mut Tab, size: Vec2) -> HashMap<String, UiControl> {
        let mut widgets = HashMap::new();
        let mut output = ctx.run_ui(
            RawInput { screen_rect: Some(Rect::from_min_size(Pos2::ZERO, size)), ..Default::default() },
            |ui| {
                patch_view(ui, tab, false, false, &mut widgets);
            },
        );
        output.textures_delta.clear();
        widgets
    }

    fn same_row(widgets: &HashMap<String, UiControl>, a: &str, b: &str) -> bool {
        (widgets[a].rect.center().y - widgets[b].rect.center().y).abs() < 2.0
    }

    #[test]
    fn a_short_wide_pane_keeps_one_row_with_full_names_and_a_wide_find_field() {
        // 200 px tall: height used to switch the header to two short rows.
        let ctx = Context::default();
        let mut tab = tab();
        let size = vec2(884.0, 200.0);
        frame(&ctx, &mut tab, size);
        let widgets = frame(&ctx, &mut tab, size);
        for key in ["diff-tools-menu", "diff-split", "diff-find", "diff-search", "diff-syntax", "diff-words"] {
            assert!(same_row(&widgets, "diff-unified", key), "{key} is on the one row");
        }
        let find = widgets["diff-find"].rect;
        assert!((200.0..=360.0).contains(&find.width()), "Find is {} px", find.width());
        assert!(find.left() > widgets["diff-split"].rect.right(), "Find follows the layout toggle");
        assert!(widgets["diff-syntax"].rect.left() >= find.right(), "Syntax follows Find");
        assert!(widgets["diff-words"].rect.right() <= size.x - 12.0 + 0.5, "nothing spills out of the strip");
        // Side by side keeps its name: wider than Unified, as Split would not be.
        assert!(widgets["diff-split"].rect.width() > widgets["diff-unified"].rect.width());
        // The arrows sit inside the field, after its text.
        for key in ["diff-search-prev", "diff-search-next"] {
            assert!(find.contains_rect(widgets[key].rect), "{key} is inside Find");
            assert!(widgets[key].rect.left() >= widgets["diff-search"].rect.right());
        }
    }

    #[test]
    fn narrower_panes_put_the_controls_on_a_second_row_and_the_narrowest_moves_words_into_the_menu() {
        for (width, words) in [(600.0, true), (420.0, false)] {
            let ctx = Context::default();
            let mut tab = tab();
            let size = vec2(width, 600.0);
            frame(&ctx, &mut tab, size);
            let widgets = frame(&ctx, &mut tab, size);
            assert!(
                widgets["diff-unified"].rect.top() >= widgets["diff-tools-menu"].rect.bottom(),
                "{width}: the controls are below the file"
            );
            for key in ["diff-split", "diff-find", "diff-syntax"] {
                assert!(same_row(&widgets, "diff-unified", key), "{width}: {key} is on the controls row");
            }
            assert_eq!(widgets.contains_key("diff-words"), words, "{width}: Words in the row");
            let find = widgets["diff-find"].rect;
            assert!(find.left() > widgets["diff-split"].rect.right());
            assert!(widgets["diff-syntax"].rect.left() >= find.right(), "{width}: Find stops before Syntax");
            let last = if words { "diff-words" } else { "diff-syntax" };
            assert!(widgets[last].rect.right() <= width - 12.0 + 0.5, "{width}: nothing spills out of the strip");
        }
    }

    #[test]
    fn a_very_narrow_pane_gives_find_its_own_row_with_its_buttons_inside() {
        for query in ["", "backoff"] {
            let ctx = Context::default();
            let mut tab = tab();
            tab.diff_tools.query = query.into();
            let size = vec2(260.0, 600.0);
            frame(&ctx, &mut tab, size);
            let widgets = frame(&ctx, &mut tab, size);
            let (find, syntax) = (widgets["diff-find"].rect, widgets["diff-syntax"].rect);
            assert!(find.top() >= widgets["diff-unified"].rect.bottom(), "{query:?}: Find is below the controls");
            assert!(!find.intersects(syntax) && !find.intersects(widgets["diff-split"].rect), "{query:?}: nothing overlaps");
            assert!(find.right() <= size.x - 12.0 + 0.5 && syntax.right() <= size.x - 12.0 + 0.5, "{query:?}: inside the strip");
            let buttons: &[&str] = if query.is_empty() {
                &["diff-search-prev", "diff-search-next"]
            } else {
                &["diff-search-prev", "diff-search-next", "diff-search-clear"]
            };
            for key in buttons {
                assert!(find.contains_rect(widgets[*key].rect), "{query:?}: {key} is inside Find");
            }
        }
    }
}
