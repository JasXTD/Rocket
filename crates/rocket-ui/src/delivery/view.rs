use super::*;

type Widgets = HashMap<String, UiControl>;

fn button(ui: &mut Ui, widgets: &mut Widgets, id: &str, label: &str, primary: bool, enabled: bool) -> bool {
    let r = if primary {
        pages::primary(ui, enabled, label)
    } else {
        pages::ghost(ui, enabled, label)
    };
    control(widgets, id, &r, ui.clip_rect());
    r.clicked()
}

fn connect(ui: &mut Ui, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    ui.horizontal_wrapped(|ui| {
        ui.label(tr("Connect a GitHub.com account to make changes."));
        if button(ui, widgets, "delivery-connect", tr("Accounts"), false, true) {
            intents.push(Intent::Actions(ActionsIntent::Connect {
                host: ForgeProvider::GitHub,
                server: "https://github.com".into(),
            }));
        }
    });
}

fn message(ui: &mut Ui, panel: &Panel, widgets: &mut Widgets) {
    for (text, color, id) in [
        (&panel.success, GREEN(), "delivery-success"),
        (&panel.error, RED(), "delivery-error"),
    ] {
        if let Some(text) = text {
            let r = ui.add(Label::new(RichText::new(text).color(color)).wrap());
            control(widgets, id, &r, ui.clip_rect());
        }
    }
}

fn card(
    ui: &mut Ui,
    widgets: &mut Widgets,
    list: bool,
    key: impl AsIdSalt,
    contents: impl FnOnce(&mut Ui, &mut Widgets),
) {
    let id = if list {
        "delivery-list-scroll"
    } else {
        "delivery-scroll"
    };
    Frame::new()
        .corner_radius(9)
        .fill(VIEW_PANEL())
        .stroke(Stroke::new(1.0, CARD_STROKE()))
        .inner_margin(if list {
            Margin::same(8)
        } else {
            Margin::symmetric(18, 12)
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            let area = ScrollArea::vertical()
                .id_salt((id, key))
                .auto_shrink([false, false])
                .show(ui, |ui| {
                    ui.set_width(ui.available_width());
                    ui.spacing_mut().item_spacing.y = if list { 4.0 } else { 9.0 };
                    contents(ui, widgets);
                });
            pages::region(widgets, id, area.inner_rect.intersect(ui.clip_rect()), true);
        });
}

fn body(ui: &mut Ui, contents: impl FnOnce(&mut Ui)) {
    Frame::new()
        .inner_margin(Margin {
            left: 20,
            right: 20,
            top: 2,
            bottom: 16,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            contents(ui);
        });
}

pub(crate) fn workflow(
    ui: &mut Ui,
    tab: &mut Tab,
    open: bool,
    intents: &mut Vec<Intent>,
    widgets: &mut Widgets,
) -> bool {
    let state = &mut tab.delivery;
    if !state.running_workflow() && !open {
        if state.workflow.success.is_some() {
            Frame::new()
                .inner_margin(Margin::symmetric(24, 4))
                .show(ui, |ui| message(ui, &state.workflow, widgets));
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
            state.workflow.ask(ui, Command::Workflows);
        }
    }
    let state = &mut tab.delivery;
    body(ui, |ui| {
        if !state.live {
            connect(ui, intents, widgets);
            if button(ui, widgets, "delivery-back", tr("Back"), false, !state.workflow.busy()) {
                state.workflow = Panel::default();
            }
        } else {
            editor(ui, widgets, intents, state, true);
        }
    });
    true
}

pub(crate) fn releases(ui: &mut Ui, tab: &mut Tab, intents: &mut Vec<Intent>, widgets: &mut Widgets) {
    ui.set_clip_rect(ui.clip_rect().intersect(ui.available_rect_before_wrap()));
    let branch = actions::current_branch(tab);
    let state = &mut tab.delivery;
    let subtitle = state
        .scope
        .as_ref()
        .map(|(repo, session)| format!("GitHub · {} · @{}", repo.path(), session.login()));
    pages::header_with(
        ui,
        |p, tile| icon(p, tile.shrink(10.0), Icon::Tag, BLUE()),
        tr("Releases"),
        subtitle.as_deref().unwrap_or("GitHub.com"),
        |ui| {
            if state.scope.is_none() || state.release.form.is_some() {
                return;
            }
            let ready = !state.release.busy();
            if state.live && button(ui, widgets, "delivery-new", tr("New draft"), true, ready) {
                state.release.edit(GitHubRequest::Create {
                    tag: String::new(),
                    title: String::new(),
                    target: branch.unwrap_or_default(),
                    notes: String::new(),
                    prerelease: false,
                });
            }
            let r = crate::chrome::icon_button(ui, Icon::Refresh, ready, false, 28.0).on_hover_text(tr("Refresh"));
            control(widgets, "delivery-refresh", &r, ui.clip_rect());
            if r.clicked() {
                state.release.ask(ui, Command::Releases(state.page.max(1)));
            }
        },
    );
    body(ui, |ui| {
        if state.scope.is_none() {
            let github = tab.snapshot.as_ref().is_some_and(|s| {
                s.remotes.iter().flat_map(|r| &r.urls).any(|url| {
                    ForgeRepository::from_known_remote(url)
                        .is_some_and(|r| r.config().provider() == ForgeProvider::GitHub)
                })
            });
            if github {
                connect(ui, intents, widgets);
            } else {
                pages::note(ui, tr("Add a GitHub.com remote to see releases."));
            }
            return;
        }
        if !state.live {
            connect(ui, intents, widgets);
        }
        if state.release.form.is_some() {
            editor(ui, widgets, intents, state, false);
            return;
        }
        message(ui, &state.release, widgets);
        if state.release.busy() {
            ui.spinner();
            return;
        }
        if state.releases.is_empty() && state.page <= 1 {
            if state.release.error.is_none() {
                pages::note(ui, tr("No releases yet"));
            }
            return;
        }
        if ui.available_width() >= 745.0 {
            let width = (ui.available_width() * 0.34).clamp(275.0, 410.0);
            ui.horizontal_top(|ui| {
                ui.allocate_ui_with_layout(vec2(width, ui.available_height()), Layout::top_down(Align::Min), |ui| {
                    ui.set_width(width);
                    list(ui, widgets, state);
                });
                ui.add_space(6.0);
                ui.vertical(|ui| details(ui, widgets, state));
            });
        } else if state.focused {
            if button(ui, widgets, "delivery-back", tr("Back"), false, true) {
                state.focused = false;
            }
            details(ui, widgets, state);
        } else {
            list(ui, widgets, state);
        }
    });
}

fn list(ui: &mut Ui, widgets: &mut Widgets, state: &mut State) {
    card(ui, widgets, true, state.page, |ui, widgets| {
        for release in &state.releases {
            let mut pills = Vec::new();
            if release.draft {
                pills.push((tr("Draft").into(), AMBER()));
            }
            if release.prerelease && !release.draft {
                pills.push((tr("Pre-release").into(), BLUE()));
            }
            let row = pages::Row {
                image: Icon::Tag,
                title: &release.tag,
                detail: &release.title,
                pills,
                indent: 0.0,
            };
            let r = pages::row(ui, row, state.selected == Some(release.id), true);
            control(widgets, format!("delivery-release-{}", release.id), &r, ui.clip_rect());
            if r.clicked() {
                state.selected = Some(release.id);
                state.focused = true;
                state.latest = false;
                state.release.success = None;
            }
        }
        if state.page > 1 || state.more {
            ui.horizontal_wrapped(|ui| {
                if button(ui, widgets, "delivery-previous", tr("Previous"), false, state.page > 1) {
                    state.release.ask(ui, Command::Releases(state.page - 1));
                }
                if button(ui, widgets, "delivery-next", tr("Next"), false, state.more) {
                    state.release.ask(ui, Command::Releases(state.page + 1));
                }
            });
        }
    });
}

fn heading(ui: &mut Ui, text: &str) {
    ui.add(Label::new(RichText::new(text).font(semibold(17.0))).wrap());
}

fn details(ui: &mut Ui, widgets: &mut Widgets, state: &mut State) {
    let Some(r) = state.releases.iter().find(|r| Some(r.id) == state.selected) else {
        return;
    };
    card(ui, widgets, false, r.id, |ui, widgets| {
        heading(ui, if r.title.is_empty() { &r.tag } else { &r.title });
        ui.label(
            RichText::new(format!(
                "{}  ·  {}  ·  #{}",
                r.tag,
                if r.draft { tr("Draft") } else { tr("Published") },
                r.id
            ))
            .color(BLUE()),
        );
        if r.prerelease {
            ui.strong(tr("Pre-release"));
        }
        ui.add(Label::new(RichText::new(&r.target).monospace().color(MUTED())).wrap());
        if r.draft && state.live {
            if !r.prerelease {
                let check = ui.checkbox(&mut state.latest, tr("Mark as latest"));
                control(widgets, "delivery-latest", &check, ui.clip_rect());
            }
            ui.horizontal_wrapped(|ui| {
                if button(ui, widgets, "delivery-upload", tr("Upload asset"), false, true) {
                    state.release.edit(GitHubRequest::Upload {
                        release_id: r.id,
                        file: PathBuf::new(),
                    });
                }
                if button(ui, widgets, "delivery-publish", tr("Review and publish"), true, true) {
                    state.release.edit(GitHubRequest::Publish {
                        release_id: r.id,
                        latest: state.latest && !r.prerelease,
                    });
                    state.release.ask(ui, Command::Preview);
                }
            });
        }
        ui.separator();
        pages::caption(ui, &format!("{}  ·  {}", tr("Assets"), r.assets.len()));
        for (name, bytes) in &r.assets {
            let size = if *bytes < 1024 {
                format!("{bytes} B")
            } else {
                crate::explore::size(*bytes)
            };
            ui.add(Label::new(format!("{name}   ·   {size}")).wrap());
        }
        if !r.notes.is_empty() {
            ui.separator();
            pages::caption(ui, tr("Release notes"));
            ui.add(Label::new(&r.notes).wrap());
        }
    });
}

fn field(ui: &mut Ui, widgets: &mut Widgets, id: &str, label: &str, text: &mut String, rows: usize) {
    let caption = ui.label(RichText::new(label).color(MUTED()));
    let edit = if rows == 1 {
        TextEdit::singleline(text)
    } else {
        TextEdit::multiline(text).desired_rows(rows)
    };
    let r = ui
        .add(edit.id_salt(id).desired_width(f32::INFINITY))
        .labelled_by(caption.id);
    control(widgets, id, &r, ui.clip_rect());
}

fn editor(ui: &mut Ui, widgets: &mut Widgets, intents: &mut Vec<Intent>, state: &mut State, run: bool) {
    let panel = if run { &mut state.workflow } else { &mut state.release };
    let Some((repo, session)) = &state.scope else { return };
    let Some(request) = &panel.form else { return };
    let title = match request {
        GitHubRequest::Run { .. } => tr("Run workflow"),
        GitHubRequest::Create { .. } => tr("New draft"),
        GitHubRequest::Upload { .. } => tr("Upload asset"),
        GitHubRequest::Publish { .. } => tr("Publish release"),
    };
    let key = (std::mem::discriminant(request), panel.preview.is_some(), panel.busy());
    card(ui, widgets, false, key, |ui, widgets| {
        heading(ui, title);
        message(ui, panel, widgets);
        if panel.busy() {
            ui.horizontal(|ui| {
                ui.spinner();
                ui.label(match panel.stage {
                    _ if panel.stopping => tr("Stopping…"),
                    Some(GitHubUploadProgress::Transferring(100)) => tr("Checking…"),
                    Some(GitHubUploadProgress::Transferring(_)) => tr("Uploading…"),
                    Some(GitHubUploadProgress::Verifying) => tr("Verifying…"),
                    None if panel.write.is_some() => tr("Preparing…"),
                    None => tr("Checking…"),
                });
            });
            if let Some(GitHubUploadProgress::Transferring(percent)) = panel.stage {
                let r = ui.add(ProgressBar::new(f32::from(percent) / 100.0).show_percentage());
                let id = if percent == 100 {
                    "delivery-transferred"
                } else {
                    "delivery-progress"
                };
                control(widgets, id, &r, ui.clip_rect());
            }
            if let (Some(task), Some(GitHubRequest::Upload { file, .. })) = (&panel.write, &panel.form) {
                pages::field(ui, tr("File"), &crate::views::display_path(file), true);
                if panel.stage != Some(GitHubUploadProgress::Verifying)
                    && button(ui, widgets, "delivery-stop", tr("Stop"), false, !panel.stopping)
                {
                    task.cancel();
                    panel.stopping = true;
                }
            }
            if panel.read.is_some() && button(ui, widgets, "delivery-cancel", tr("Cancel"), false, true) {
                panel.read = None;
                if matches!(panel.form, Some(GitHubRequest::Publish { .. })) {
                    panel.form = None;
                }
            }
            return;
        }
        if let Some(preview) = panel.preview.as_deref() {
            let reviewed = pages::well(ui, |ui| {
                pages::field(
                    ui,
                    tr("Repository"),
                    &format!(
                        "{} · {} · @{}",
                        repo.path(),
                        if preview.plan().private {
                            tr("Private")
                        } else {
                            tr("Public")
                        },
                        session.login()
                    ),
                    false,
                );
                pages::field(ui, tr("Commit"), &preview.plan().commit, true);
                review(ui, preview);
                ui.min_rect()
            });
            pages::region(widgets, "delivery-review", reviewed.intersect(ui.clip_rect()), true);
            let confirm = match preview.request() {
                GitHubRequest::Create { .. } => tr("Create draft"),
                _ => title,
            };
            let publish = matches!(preview.request(), GitHubRequest::Publish { .. });
            ui.horizontal_wrapped(|ui| {
                if button(ui, widgets, "delivery-edit", tr("Back"), false, true) {
                    panel.preview = None;
                    if publish {
                        panel.form = None;
                    }
                }
                if button(ui, widgets, "delivery-confirm", confirm, true, state.live) {
                    panel.ask(ui, Command::Confirm);
                }
            });
            return;
        }
        let can_review = match panel.form.as_mut().unwrap() {
            GitHubRequest::Run {
                workflow, reference, ..
            } => {
                let name = state
                    .workflows
                    .iter()
                    .find(|w| w.id.to_string() == *workflow)
                    .map(|w| w.path.as_str())
                    .unwrap_or(tr("Choose a workflow"));
                let dropdown = ComboBox::from_id_salt("delivery-workflows")
                    .width(ui.available_width())
                    .selected_text(name)
                    .show_ui(ui, |ui| {
                        for w in &state.workflows {
                            let r = ui.selectable_value(workflow, w.id.to_string(), format!("{} · {}", w.name, w.path));
                            control(widgets, format!("delivery-workflow-{}", w.id), &r, ui.clip_rect());
                        }
                    });
                control(widgets, "delivery-workflows", &dropdown.response, ui.clip_rect());
                if state.workflows.is_empty() {
                    if panel.error.is_none() {
                        pages::note(ui, tr("No active workflows found."));
                    }
                    if button(ui, widgets, "delivery-retry", tr("Refresh"), false, true) {
                        panel.next = Some(Command::Workflows);
                        panel.error = None;
                        ui.ctx().request_repaint();
                    }
                }
                pages::note(
                    ui,
                    tr("Choose a workflow with workflow_dispatch. Do not enter secrets."),
                );
                field(ui, widgets, "delivery-ref", tr("Branch or tag"), reference, 1);
                field(
                    ui,
                    widgets,
                    "delivery-inputs",
                    tr("Inputs (one NAME=value per line)"),
                    &mut state.inputs,
                    4,
                );
                !workflow.is_empty() && !reference.trim().is_empty()
            }
            GitHubRequest::Create {
                tag,
                target,
                title,
                notes,
                prerelease,
            } => {
                field(ui, widgets, "delivery-tag", tr("Tag name"), tag, 1);
                field(ui, widgets, "delivery-target", tr("Branch or commit SHA"), target, 1);
                field(ui, widgets, "delivery-title", tr("Title"), title, 1);
                field(ui, widgets, "delivery-notes", tr("Release notes"), notes, 5);
                let r = ui.checkbox(prerelease, tr("Pre-release"));
                control(widgets, "delivery-prerelease", &r, ui.clip_rect());
                !tag.is_empty() && !target.is_empty() && !title.trim().is_empty()
            }
            GitHubRequest::Upload { release_id, file } => {
                if let Some(r) = state.releases.iter().find(|r| r.id == *release_id) {
                    pages::field(ui, tr("Draft"), &format!("{} · #{}", r.tag, r.id), false);
                }
                if !file.as_os_str().is_empty() {
                    pages::field(ui, tr("File"), &crate::views::display_path(file), true);
                }
                if button(ui, widgets, "delivery-browse", tr("Browse"), false, true) {
                    intents.push(Intent::Actions(ActionsIntent::PickAsset));
                }
                !file.as_os_str().is_empty()
            }
            GitHubRequest::Publish { .. } => true,
        };
        ui.horizontal_wrapped(|ui| {
            if button(ui, widgets, "delivery-cancel", tr("Cancel"), false, true) {
                *panel = Panel::default();
            }
            if button(
                ui,
                widgets,
                "delivery-preview",
                tr("Review"),
                true,
                can_review && state.live,
            ) {
                panel.ask(ui, Command::Preview);
            }
        });
    });
}

fn file_summary(ui: &mut Ui, file: &GitHubFile) {
    ui.add(Label::new(format!("{}  ·  {} B", file.name, file.size)).wrap());
    pages::field(ui, "SHA-256", &file.sha256, true);
}

fn review(ui: &mut Ui, preview: &GitHubPreview) {
    let plan = preview.plan();
    match (&plan.change, preview.request()) {
        (GitHubChange::Run { workflow_id, path }, GitHubRequest::Run { reference, inputs, .. }) => {
            pages::field(ui, tr("Workflow"), &format!("{path} · #{workflow_id}"), true);
            pages::field(ui, tr("Branch or tag"), reference, true);
            for (key, value) in inputs {
                ui.add(Label::new(RichText::new(format!("{key}={value}")).monospace()).wrap());
            }
        }
        (
            GitHubChange::Create,
            GitHubRequest::Create {
                tag,
                target,
                title,
                notes,
                prerelease,
            },
        ) => {
            pages::field(ui, tr("Tag name"), tag, true);
            pages::field(ui, tr("Branch or commit SHA"), target, true);
            release_text(ui, title, notes, *prerelease);
        }
        (GitHubChange::Upload { draft, file }, _) => {
            pages::field(ui, tr("Draft"), &format!("{} · #{}", draft.tag, draft.id), true);
            pages::field(ui, tr("Title"), &draft.title, false);
            file_summary(ui, file);
        }
        (GitHubChange::Publish { draft }, GitHubRequest::Publish { latest, .. }) => {
            pages::field(ui, tr("Draft"), &format!("{} · #{}", draft.tag, draft.id), true);
            if draft.target != plan.commit {
                pages::field(ui, tr("Branch or commit SHA"), &draft.target, true);
            }
            if *latest {
                ui.strong(tr("Mark as latest"));
            }
            release_text(ui, &draft.title, &draft.notes, draft.prerelease);
            ui.separator();
            pages::caption(ui, &format!("{} · {}", tr("Assets"), draft.assets.len()));
            for asset in &draft.assets {
                file_summary(ui, &asset.file);
                if !asset.label.is_empty() {
                    ui.label(&asset.label);
                }
            }
            ui.separator();
            ui.colored_label(
                AMBER(),
                tr("Publishing makes this release and its assets visible to everyone who can read the repository."),
            );
        }
        _ => unreachable!("the GitHub preview binds the request to the change"),
    }
    if !plan.tag_exists && matches!(plan.change, GitHubChange::Create | GitHubChange::Publish { .. }) {
        ui.label(tr("Publishing will create the tag at this commit."));
    }
}

fn release_text(ui: &mut Ui, title: &str, notes: &str, prerelease: bool) {
    pages::field(ui, tr("Title"), title, false);
    if prerelease {
        ui.strong(tr("Pre-release"));
    }
    if !notes.is_empty() {
        pages::caption(ui, tr("Release notes"));
        ui.add(Label::new(notes).wrap());
    }
}
