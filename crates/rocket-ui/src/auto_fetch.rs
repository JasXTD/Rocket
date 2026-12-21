//! Automatic fetch: every remote of every open repository, every few minutes, when
//! turned on in Preferences. It never prompts, prunes or merges, and steps aside
//! when a write starts. A failure is shown quietly and retried at the next interval.
use crate::{app::*, backend::user_error, i18n::{tr, trf}, pages, style::*};
use eframe::egui::*;
use rocket_git::*;
use std::{
    collections::HashMap,
    time::{Duration, Instant},
};

/// One repository's automatic fetch.
#[derive(Default)]
pub struct TabFetch {
    next: Option<Instant>,
    interval: Duration,
    task: Option<WriteTask<QuietFetchReport>>,
    /// A completed fetch still needs a read, even if the watcher is off.
    refresh_due: bool,
    /// When the last fetch finished, and each remote that failed with the reason.
    pub last: Option<(Instant, Vec<String>)>,
}
impl TabFetch {
    pub fn running(&self) -> bool {
        self.task.as_ref().is_some_and(|task| !task.is_cancelled())
    }
    fn stop(&mut self) {
        if let Some(task) = &self.task {
            // Keep the receiver until Git has finished updating refs.
            task.cancel();
            self.next = None;
        }
    }
    fn poll(&mut self, now: Instant, interval: Option<Duration>) {
        let Some(task) = &mut self.task else { return };
        let Some(result) = task.try_finish() else {
            if interval.is_none() {
                self.stop();
            }
            return;
        };
        let stopped = task.is_cancelled();
        self.task = None;
        self.next = interval.map(|duration| now + duration);
        if stopped {
            // Earlier remotes can commit refs even when the last command
            // stops without a report. Reconcile once the worker has exited.
            self.refresh_due = true;
            return;
        }
        let failures = match result {
            Ok(report) => {
                self.refresh_due |= report.needs_refresh();
                report.errors()
                    .map(|(name, error)| format!("{}: {}", display(name), user_error(error)))
                    .collect()
            }
            Err(e) => vec![user_error(&e)],
        };
        self.last = Some((now, failures));
    }
    /// Time until the next attempt.
    pub fn due_in(&self) -> Option<Duration> {
        self.next
            .map(|next| next.saturating_duration_since(Instant::now()))
    }
}

#[derive(Default)]
pub struct AutoFetch {
    /// Minutes between fetches; 0 is off. Saved with the preferences.
    pub minutes: u16,
    /// A shorter interval, set only by the isolated MCP fixture host.
    pub test_interval: Option<Duration>,
    /// Set by hosts that must not contact remotes (the MCP host without its marker).
    pub blocked: bool,
    pub tabs: HashMap<u64, TabFetch>,
}
impl AutoFetch {
    fn interval(&self) -> Option<Duration> {
        (self.minutes != 0 && !self.blocked).then(|| {
            self.test_interval
                .unwrap_or(Duration::from_secs(u64::from(self.minutes) * 60))
        })
    }
    /// Stop a running fetch of this repository, for example because a write is
    /// starting; the next attempt is a full interval later.
    pub fn stand_aside(&mut self, tab: u64) {
        if let Some(state) = self.tabs.get_mut(&tab) {
            state.stop();
        }
    }
    /// Fetch All can finish while this tab is still writing or loading.
    pub(crate) fn request_refresh(&mut self, tab: u64) {
        self.tabs.entry(tab).or_default().refresh_due = true;
    }
}

/// Preferences: the switch and, while on, the interval. Off by default.
pub(crate) fn preferences(
    ui: &mut Ui,
    minutes: &mut u16,
    widgets: &mut HashMap<String, UiControl>,
) {
    let mut on = *minutes != 0;
    let r = crate::preferences::bar_switch_row(
        ui,
        widgets,
        "pref-auto-fetch",
        &mut on,
        tr("Fetch remotes automatically"),
        tr("All remotes of open repositories"),
        "",
    );
    if r.changed() {
        *minutes = if on { 15 } else { 0 };
    }
    if *minutes != 0 {
        Frame::new()
            .inner_margin(Margin {
                left: 14,
                right: 14,
                top: 0,
                bottom: 12,
            })
            .show(ui, |ui| {
                ui.horizontal(|ui| {
                    ui.spacing_mut().item_spacing.x = 10.0;
                    ui.label(RichText::new(tr("Every")).color(MUTED()));
                    let choices = &crate::persistence::AUTO_FETCH_MINUTES[1..];
                    let labels: Vec<String> = choices.iter().map(|c| trf!("{c} min", c)).collect();
                    let items: Vec<(&str, bool)> = choices
                        .iter()
                        .zip(&labels)
                        .map(|(c, label)| (label.as_str(), *minutes == *c))
                        .collect();
                    let ids: Vec<String> = choices.iter().map(|c| format!("pref-auto-fetch-{c}")).collect();
                    if let Some(i) = crate::preferences::choices(ui, widgets, &items, &ids) {
                        *minutes = choices[i];
                    }
                });
            });
    }
}

impl Rocket {
    pub(crate) fn poll_auto_fetch(&mut self) {
        let interval = self.auto_fetch.interval();
        if interval.is_none() && self.auto_fetch.tabs.is_empty() {
            return;
        }
        let now = Instant::now();
        let open: Vec<(u64, std::path::PathBuf, bool)> = self
            .tabs
            .iter()
            // A preview is a bare, on-demand clone without branch refspecs.
            .filter(|t| !t.is_preview())
            .map(|t| (t.id, t.path.clone(), t.loading()))
            .collect();
        self.auto_fetch
            .tabs
            .retain(|id, _| open.iter().any(|(t, ..)| t == id));
        let idle = self.write.is_none() && !self.quitting && !self.benchmark.running();
        let mut changed = Vec::new();
        for (id, path, loading) in open {
            let state = self.auto_fetch.tabs.entry(id).or_default();
            if let Some(interval) = interval && state.interval != interval {
                state.interval = interval;
                state.next = None;
            }
            state.poll(now, interval);
            if state.task.is_some() {
                self.context.request_repaint_after(Duration::from_secs(1));
                continue;
            }
            let refresh = state.refresh_due && idle && !loading && self.backend.is_some();
            if refresh {
                changed.push(id);
                state.refresh_due = false;
            }
            let Some(interval) = interval else {
                if !state.refresh_due {
                    self.auto_fetch.tabs.remove(&id);
                }
                continue;
            };
            let next = *state.next.get_or_insert(now + interval);
            if !refresh && now >= next && idle && !loading {
                let Some(backend) = self.backend.clone() else {
                    continue;
                };
                let tags = self.general.fetch_tags;
                let context = self.context.clone();
                let viewport = context.viewport_id();
                match WriteTask::spawn_with_wake(
                    move |cancel| backend.fetch_all_quietly(&path, tags, &cancel),
                    move || context.request_repaint_of(viewport),
                ) {
                    Ok(task) => state.task = Some(task),
                    Err(e) => {
                        state.next = Some(now + interval);
                        state.last = Some((now, vec![user_error(&e)]));
                    }
                }
            }
            // Idle windows have no frame loop. Completion wakes us immediately;
            // also check for a disconnected worker while a fetch is running.
            if state.running() {
                self.context.request_repaint_after(Duration::from_secs(1));
            } else if let Some(due) = state.next.filter(|due| *due > now) {
                self.context.request_repaint_after(due - now);
            }
        }
        for id in changed {
            self.refresh(id);
        }
    }

    /// Status bar: a quiet note while fetching automatically or after a failure.
    pub(crate) fn auto_fetch_status(&mut self, ui: &mut Ui) {
        let Some(id) = self.tab().map(|t| t.id) else {
            return;
        };
        let Some(state) = self.auto_fetch.tabs.get(&id) else {
            return;
        };
        if state.running() {
            ui.label(RichText::new(tr("Fetching…")).size(11.5).color(FAINT()))
                .on_hover_text(
                    tr("Automatic fetch of every remote. It never prompts, prunes or merges."),
                );
            let r = ui.add(Button::new(RichText::new(tr("Stop")).size(11.5)).frame(false));
            pages::control(
                &mut self.frame_widgets,
                "auto-fetch-stop",
                &r,
                ui.clip_rect(),
            );
            if r.clicked() {
                self.auto_fetch.stand_aside(id);
            }
        } else if let Some((_, failures)) = &state.last
            && !failures.is_empty()
        {
            let r = ui
                .label(
                    RichText::new(tr("Automatic fetch failed"))
                        .size(11.5)
                        .color(AMBER()),
                )
                .on_hover_text(format!(
                    "{}\n{}",
                    failures.join("\n"),
                    tr("Retried at the next interval. Automatic fetch never asks for credentials; fetch manually to sign in.")
                ));
            pages::control(
                &mut self.frame_widgets,
                "auto-fetch-failed",
                &r,
                ui.clip_rect(),
            );
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn a_running_fetch_steps_aside_for_a_write() {
        let task = WriteTask::spawn(|cancel: CancellationToken| -> Result<QuietFetchReport> {
            while !cancel.is_cancelled() {
                std::thread::sleep(Duration::from_millis(5));
            }
            Err(Error::Cancelled)
        })
        .unwrap();
        let mut fetch = AutoFetch {
            minutes: 5,
            ..Default::default()
        };
        fetch.tabs.insert(
            1,
            TabFetch {
                next: Some(Instant::now()),
                task: Some(task),
                ..Default::default()
            },
        );
        assert!(fetch.tabs[&1].running());
        fetch.stand_aside(1);
        assert!(!fetch.tabs[&1].running() && fetch.tabs[&1].next.is_none());
        assert_eq!(fetch.interval(), Some(Duration::from_secs(300)));
        fetch.blocked = true;
        assert_eq!(fetch.interval(), None);
    }
}

#[cfg(test)]
pub(crate) mod flow_tests {
    use crate::{batch::flow_tests::open, test_common as common};
    use eframe::egui::{Context, RawInput, ViewportId};
    use rocket_git::{FetchTags, QuietFetchReport, WriteTask};
    use std::{
        sync::mpsc,
        thread,
        time::{Duration, Instant},
    };

    // Hold the worker after a real remote-tracking ref has moved, before
    // publishing its report. Stop can now land in that window deterministically.
    pub(crate) fn paused_fetch(f: &common::Fixture) -> (WriteTask<QuietFetchReport>, mpsc::Sender<()>) {
        f.run(&["remote", "add", "origin", f.repository.to_str().unwrap()]);
        let repo = f.repo();
        let (changed, ready) = mpsc::channel();
        let (release, gate) = mpsc::channel();
        let timeout = Duration::from_secs(60);
        let task = WriteTask::spawn(move |cancel| {
            let report = repo.fetch_all_quietly(FetchTags::None, &cancel)?;
            assert!(report.changed());
            changed.send(()).unwrap();
            gate.recv_timeout(timeout).unwrap();
            assert!(cancel.is_cancelled());
            Ok(report)
        }).unwrap();
        ready.recv_timeout(timeout).unwrap();
        (task, release)
    }

    #[test]
    fn stopped_fetch_refreshes_only_after_the_worker_finishes() {
        common::isolated(
            "ROCKET_AUTO_FETCH_UI_CASE",
            "auto_fetch::flow_tests::stopped_fetch_refreshes_only_after_the_worker_finishes",
            || {
                for disable in [false, true] {
                    let f = common::Fixture::new();
                    f.write("a", "base");
                    f.commit("base");
                    let ctx = Context::default();
                    let mut app = open(&ctx, &f);
                    let id = app.tabs[0].id;
                    app.auto_fetch.minutes = 5;
                    let (task, release) = paused_fetch(&f);
                    app.auto_fetch.tabs.insert(id, super::TabFetch { task: Some(task), ..Default::default() });
                    if disable {
                        app.auto_fetch.minutes = 0;
                    } else {
                        app.auto_fetch.stand_aside(id);
                    }
                    app.poll_auto_fetch();
                    assert!(app.tabs[0].refresh.is_none());
                    assert!(app.auto_fetch.tabs[&id].task.as_ref().unwrap().is_cancelled());
                    release.send(()).unwrap();
                    let until = Instant::now() + Duration::from_secs(10);
                    while app.tabs[0].refresh.is_none() {
                        app.poll_auto_fetch();
                        assert!(Instant::now() < until);
                        thread::yield_now();
                    }
                    crate::batch::flow_tests::wait(&ctx, &mut app);
                    assert!(app.tabs[0].snapshot.as_ref().unwrap().branches.iter()
                        .any(|b| b.reference == b"refs/remotes/origin/main"));
                    assert_eq!(app.auto_fetch.tabs.is_empty(), disable);
                }
            },
        );
    }

    #[test]
    fn auto_fetch_skips_opening_and_ready_previews() {
        common::isolated(
            "ROCKET_AUTO_FETCH_UI_CASE",
            "auto_fetch::flow_tests::auto_fetch_skips_opening_and_ready_previews",
            || {
                use crate::preview_tab::PreviewRequest;
                use rocket_git::{CloneSource, PreviewCache};
                let f = common::Fixture::new();
                f.write("a", "base");
                f.commit("base");
                f.run(&["config", "uploadpack.allowFilter", "true"]);
                let ctx = Context::default();
                let mut app = open(&ctx, &f);
                app.preview_cache = Some(PreviewCache::open(f.root.join("previews")).unwrap());
                app.start_preview(PreviewRequest {
                    source: CloneSource::Local(f.repository.clone()),
                    url: f.repository.display().to_string(),
                    name: "fixture".into(), host: "local".into(), web: None,
                    site: "GitHub", size_kb: None, branch: None,
                }, false);
                let id = app.tabs[app.active].id;
                assert!(app.tabs[app.active].is_preview());
                app.auto_fetch.minutes = 5;
                app.poll_auto_fetch();
                assert!(!app.auto_fetch.tabs.contains_key(&id));
                let until = Instant::now() + Duration::from_secs(60);
                while app.tabs[app.active].snapshot.is_none() {
                    app.poll(&ctx);
                    assert!(Instant::now() < until, "preview did not open");
                    thread::sleep(Duration::from_millis(10));
                }
                app.poll_auto_fetch();
                assert!(!app.auto_fetch.tabs.contains_key(&id));
                assert!(app.auto_fetch.tabs.contains_key(&app.tabs[0].id));
            },
        );
    }

    #[test]
    fn fetch_completion_waits_for_another_tabs_write_without_a_watcher() {
        common::isolated(
            "ROCKET_AUTO_FETCH_UI_CASE",
            "auto_fetch::flow_tests::fetch_completion_waits_for_another_tabs_write_without_a_watcher",
            || {
                use super::*;
                let f = common::Fixture::new();
                let ctx = Context::default();
                let mut app = open(&ctx, &f);
                app.tabs.push(Tab::new(f.root.join("other"), None));
                app.auto_refresh = false;
                app.auto_fetch.minutes = 5;
                let id = app.tabs[0].id;
                let writer = app.tabs[1].id;
                let task = WriteTask::spawn(|_| Ok(Default::default())).unwrap();
                app.write = Some(ActiveWrite::without_progress(Some(writer), "stage", task));
                let task = WriteTask::spawn(|_| Ok(QuietFetchReport {
                    results: vec![(b"origin".to_vec(), Ok(FetchOutput {
                        output: WriteOutput { stdout: vec![], stderr: vec![] },
                        updates: Ok(vec![FetchUpdate {
                            kind: FetchUpdateKind::New, old: None,
                            new: ObjectId::parse(&"a".repeat(40)).unwrap(),
                            reference: b"refs/remotes/origin/topic".to_vec(),
                        }]),
                    }))],
                    skipped: vec![],
                })).unwrap();
                app.auto_fetch.tabs.insert(id, TabFetch { task: Some(task), ..Default::default() });
                let until = Instant::now() + Duration::from_secs(10);
                while app.auto_fetch.tabs[&id].last.is_none() {
                    app.poll_auto_fetch();
                    assert!(Instant::now() < until);
                    thread::yield_now();
                }
                assert!(app.tabs[0].refresh.is_none());
                app.write.take().unwrap().task.wait().unwrap();
                app.poll_auto_fetch();
                assert!(app.tabs[0].refresh.is_some());
                assert!(!app.auto_fetch.tabs[&id].refresh_due);
                app.auto_fetch.tabs.get_mut(&writer).unwrap().refresh_due = true;
                app.tabs.pop();
                app.poll_auto_fetch();
                assert!(!app.auto_fetch.tabs.contains_key(&writer));
                app.auto_fetch.tabs.get_mut(&id).unwrap().refresh_due = true;
                app.auto_fetch.minutes = 0;
                app.poll_auto_fetch();
                assert!(app.auto_fetch.tabs[&id].refresh_due); // the earlier read is still loading
                app.tabs[0].refresh = None;
                app.poll_auto_fetch();
                assert!(app.tabs[0].refresh.is_some() && app.auto_fetch.tabs.is_empty());
            },
        );
    }

    #[test]
    fn idle_window_requests_a_wake_for_the_next_auto_fetch() {
        common::isolated(
            "ROCKET_AUTO_FETCH_UI_CASE",
            "auto_fetch::flow_tests::idle_window_requests_a_wake_for_the_next_auto_fetch",
            || {
                let f = common::Fixture::new();
                let ctx = Context::default();
                let mut app = open(&ctx, &f);
                app.auto_fetch.minutes = 5;
                // Drain startup repaints. No mouse events or other UI timers drive these frames.
                let frame = |app: &mut crate::app::Rocket| {
                    let output = ctx.run_ui(RawInput::default(), |_| app.poll_auto_fetch());
                    output.viewport_output[&ViewportId::ROOT].repaint_delay
                };
                frame(&mut app);
                frame(&mut app);
                let delay = frame(&mut app);
                assert!((Duration::from_secs(295)..=Duration::from_secs(300)).contains(&delay), "{delay:?}");
                app.auto_fetch.minutes = 0;
                assert_eq!(frame(&mut app), Duration::MAX);
            },
        );
    }

    #[test]
    fn changing_the_interval_reschedules_open_tabs_in_both_directions() {
        common::isolated(
            "ROCKET_AUTO_FETCH_UI_CASE",
            "auto_fetch::flow_tests::changing_the_interval_reschedules_open_tabs_in_both_directions",
            || {
                let f = common::Fixture::new();
                let ctx = Context::default();
                let mut app = open(&ctx, &f);
                let id = app.tabs[0].id;
                for minutes in [60, 5, 60] {
                    app.auto_fetch.minutes = minutes;
                    app.poll_auto_fetch();
                    let due = app.auto_fetch.tabs[&id].due_in().unwrap();
                    let interval = Duration::from_secs(u64::from(minutes) * 60);
                    assert!((interval - Duration::from_secs(1)..=interval).contains(&due), "{due:?}");
                }
            },
        );
    }

    #[test]
    fn automatic_fetch_runs_on_its_interval_and_refreshes_branches() {
        common::isolated(
            "ROCKET_AUTO_FETCH_UI_CASE",
            "auto_fetch::flow_tests::automatic_fetch_runs_on_its_interval_and_refreshes_branches",
            || {
                let f = common::Fixture::new();
                f.write("a.txt", "1\n");
                f.commit("base");
                let remote = f.root.join("origin.git");
                f.run(&["init", "--quiet", "--bare", remote.to_str().unwrap()]);
                f.run(&["remote", "add", "origin", remote.to_str().unwrap()]);
                f.run(&["push", "--quiet", "origin", "main", "main:arrived"]);
                f.run(&["update-ref", "-d", "refs/remotes/origin/arrived"]);
                let ctx = Context::default();
                let mut app = open(&ctx, &f);
                let id = app.tabs[0].id;
                app.auto_fetch.test_interval = Some(Duration::from_millis(200));
                app.auto_fetch.minutes = 5;
                let deadline = Instant::now() + Duration::from_secs(30);
                let tracked = |app: &crate::app::Rocket| {
                    app.tabs[0].snapshot.as_ref().is_some_and(|s| {
                        s.branches
                            .iter()
                            .any(|b| b.reference == b"refs/remotes/origin/arrived")
                    })
                };
                while !(app
                    .auto_fetch
                    .tabs
                    .get(&id)
                    .is_some_and(|t| t.last.is_some())
                    && tracked(&app))
                {
                    app.poll(&ctx);
                    assert!(Instant::now() < deadline, "no automatic fetch");
                    thread::sleep(Duration::from_millis(20));
                }
                let (_, failures) = app.auto_fetch.tabs[&id].last.clone().unwrap();
                assert!(failures.is_empty(), "{failures:?}");
                // Turned off: nothing is scheduled or running.
                app.auto_fetch.minutes = 0;
                app.poll(&ctx);
                assert!(app.auto_fetch.tabs.is_empty());
            },
        );
    }
}
