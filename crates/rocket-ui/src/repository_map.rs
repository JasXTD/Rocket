//! Per-repository immutable map reads and presentation. A dropped/superseded
//! receiver cannot publish a stale result, and Stop wins even if completion races.
use crate::{
    app::*,
    backend::{Backend, user_error},
    folder_browser::PickTarget,
    pages,
    statistics::Period,
    style::*,
};
use eframe::egui::*;
use crate::i18n::{tr, trf, trn};
use rocket_git::*;
use std::{
    collections::{HashMap, HashSet},
    sync::Arc,
};

mod code_map;
mod details;
mod drawing;
/// A card or box of the code map, for MCP state.
pub use code_map::Item as CodeItem;
mod export;
mod lists;
mod modules;
mod navigation;
mod mermaid;
mod reference;
pub use reference::ReferenceView;
#[cfg(test)]
mod tests;
const DISPLAY_NODES: usize = 240;
/// The details card beside the map.
const DETAILS_WIDTH: f32 = 300.;

pub enum MapIntent {
    Open,
    Load,
    More,
    Export,
    SaveExport,
    BrowseExport,
    Cancel,
    Switch(MapKind),
    History(String),
    People(String),
    /// Code → Folders, opened at this path.
    Code(Vec<u8>),
    /// History of commits touching this literal path, searched for the text.
    Path(Vec<u8>, String),
    InspectCommit(ObjectId),
    References { commit: ObjectId, item: CodeItem },
    SelectReference(usize),
    /// Code → Modules, for this package (None keeps the one shown).
    Modules(Option<PackageRef>),
    /// Code → Packages (true) or Folders (false), from Modules.
    CodeView(bool),
    /// Code → Folders: a read the code map needs.
    CodeRead(code_map::CodeRead),
    /// Code → Folders: Changes was chosen without a base; start from the main branch.
    ChangesBase,
}

enum MapRead {
    Refresh,
    More,
    /// Changing Code views follows the visible commit even if the branch has moved.
    Pinned { source: Arc<RepositoryMap>, refresh: u64 },
}

/// A folder and its grouped files are distinct cards, even at the same path.
#[derive(Clone, PartialEq)]
pub enum NeighborAnchor {
    Node(Vec<u8>),
    Files(Vec<u8>),
}
impl NeighborAnchor {
    pub fn key(&self) -> &[u8] {
        match self { Self::Node(key) | Self::Files(key) => key }
    }
}

#[derive(Default)]
pub struct State {
    pub kind: MapKind,
    /// Code, History, People and Code → Modules.
    pub pages: [MapPage; 4],
    /// Code shows Modules: the Code button returns to it.
    pub modules: bool,
    /// Code's diagram view stays open when switching between its three maps.
    pub mermaid: bool,
}
pub struct MapPage {
    pub revision: String,
    pub query: String,
    pub all_branches: bool,
    /// People: only commits from this period.
    pub period: Period,
    pub base: String,
    pub path_scope: String,
    pub show_scope: bool,
    pub collapsed: HashSet<Vec<u8>>,
    pub neighbor_anchor: Option<NeighborAnchor>,
    pub projected_links: Vec<MapLink>,
    pub export: Option<export::Export>,
    diagram: Option<std::result::Result<mermaid::Diagram, String>>,
    pub reference: Option<ReferenceView>,
    /// Code: packages instead of folders. People: shared files instead of the grid.
    pub alternate: bool,
    /// History: branches and merges with runs of commits folded, instead of every commit.
    pub condensed: bool,
    pub data: Option<Arc<RepositoryMap>>,
    pub selected: Option<usize>,
    /// People grid: the selected person and folder.
    pub cell: Option<(usize, usize)>,
    /// Condensed history: the selected line.
    pub line: Option<usize>,
    pub error: Option<String>,
    pub notice: Option<String>,
    pub show_details: bool,
    pub cancelling: bool,
    pub loaded_refresh: u64,
    pub visible: Vec<usize>,
    pub display_offset: usize,
    pub view_total: usize,
    pub positions: Vec<Pos2>,
    /// Folders: where each folder's own files are summed up, by folder node.
    pub file_groups: Vec<FileGroup>,
    pub zoom: f32,
    pub pan: Vec2,
    pub fit: bool,
    pub focus: bool,
    pub stale: bool,
    /// Modules: the package to read (None: the largest of the language with the most
    /// files).
    pub package: Option<PackageRef>,
    /// Modules: the whole package is chosen instead of one module.
    pub whole: bool,
    /// Modules: the list is in name order instead of most used first.
    pub by_name: bool,
    /// Modules: list rows open to show the modules inside them.
    pub expanded: HashSet<Vec<u8>>,
    /// Modules: words over the picture's columns.
    pub captions: Vec<modules::Caption>,
    units: Option<Arc<modules::Units>>,
    /// Modules: scroll the list to the chosen module on its next frame.
    list_jump: bool,
    task: Option<ReadTask<RepositoryMap>>,
    /// Until a view switch completes, its cached result may still be an older commit.
    pending_source: Option<Arc<RepositoryMap>>,
    load_refresh: u64,
    /// What the visible cards were last worked out for: search, the alternate view,
    /// and for Modules the chosen module and Whole package.
    filter_key: Option<(String, bool, Option<usize>, bool)>,
    last_canvas: Vec2,
    loaded_inputs: Option<(String, String, String, bool, Period)>,
    pending_inputs: Option<(String, String, String, bool, Period)>,
    loading_more: bool,
    /// Code → Folders opens at this path once its data is read.
    pending_path: Option<Vec<u8>>,
    topology: Option<Arc<lists::Topology>>,
    /// Code → Folders: the code map's reads, colours and layout.
    pub code: code_map::CodeMap,
}
impl Default for MapPage {
    fn default() -> Self {
        Self {
            revision: "HEAD".into(),
            query: String::new(),
            all_branches: false,
            period: Period::All,
            base: String::new(),
            path_scope: String::new(),
            show_scope: false,
            collapsed: HashSet::new(),
            neighbor_anchor: None,
            projected_links: Vec::new(),
            export: None,
            diagram: None,
            reference: None,
            alternate: false,
            condensed: true,
            data: None,
            selected: None,
            cell: None,
            line: None,
            error: None,
            notice: None,
            show_details: false,
            cancelling: false,
            loaded_refresh: 0,
            visible: Vec::new(),
            display_offset: 0,
            view_total: 0,
            positions: Vec::new(),
            file_groups: Vec::new(),
            zoom: 1.,
            pan: Vec2::ZERO,
            fit: true,
            focus: false,
            stale: false,
            package: None,
            whole: false,
            by_name: false,
            expanded: HashSet::new(),
            captions: Vec::new(),
            units: None,
            list_jump: false,
            task: None,
            pending_source: None,
            load_refresh: 0,
            filter_key: None,
            last_canvas: Vec2::ZERO,
            loaded_inputs: None,
            pending_inputs: None,
            loading_more: false,
            pending_path: None,
            topology: None,
            code: code_map::CodeMap::default(),
        }
    }
}
/// A folder's own files summed up on one card beside its subfolders.
pub struct FileGroup {
    /// None for the files at the top of the repository.
    pub folder: Option<usize>,
    pub files: usize,
    /// Raw file names when there are a few; the counted folder caption is drawn live.
    pub about: String,
    /// Where the card sits at 100% zoom.
    pub at: Pos2,
    /// Modules: the card counts the rest of this side of the picture instead.
    pub more: Option<modules::More>,
}
fn index(kind: MapKind) -> usize {
    match kind {
        MapKind::Code => 0,
        MapKind::History => 1,
        MapKind::People => 2,
        MapKind::Modules => 3,
    }
}
impl State {
    pub fn page(&self) -> &MapPage {
        &self.pages[index(self.kind)]
    }
    fn page_mut(&mut self) -> &mut MapPage {
        &mut self.pages[index(self.kind)]
    }
    /// Return whether the destination needs loading and which snapshot to use if it does.
    fn switch_code(&mut self, kind: MapKind) -> (bool, MapRead) {
        let origin = self.page();
        let (source, refresh) = match &origin.pending_source {
            Some(source) if matches!(self.kind, MapKind::Code | MapKind::Modules) => (Some(source.clone()), origin.load_refresh),
            _ => (origin.data.clone(), origin.loaded_refresh),
        };
        self.page_mut().leave_view();
        self.kind = kind;
        self.modules = kind == MapKind::Modules;
        let page = self.page_mut();
        let Some(source) = source.filter(|d| matches!(d.kind, MapKind::Code | MapKind::Modules)) else {
            return (page.data.is_none() && !page.running(), MapRead::Refresh);
        };
        // Reuse a transfer to this commit. Supersede a different one even if
        // the cached page already matches.
        let target = page.pending_source.as_ref().or(page.data.as_ref());
        let moved = target.is_none_or(|d| d.tip != source.tip || d.scope.revision != source.scope.revision);
        page.revision.clone_from(&source.scope.revision);
        if moved && kind == MapKind::Modules && let Some(package) = &page.package {
            // A package selected on another commit may no longer exist.
            let present = if package.language == ModuleLanguage::Rust {
                source.nodes.iter().any(|n| n.kind == MapNodeKind::Crate && modules::package_folder(n) == package.folder)
            } else {
                source.module_packages.iter().any(|p| p.language == package.language && p.folder == package.folder)
            };
            if !present { page.package = None; }
        }
        (moved, MapRead::Pinned { source, refresh })
    }
    pub fn running(&self) -> bool {
        self.pages
            .iter()
            .any(|p| p.running() || p.export.as_ref().is_some_and(|e| e.running()))
    }
    pub fn stop(&mut self) {
        for p in &mut self.pages {
            p.stop();
        }
    }
}
impl MapPage {
    fn finish(&mut self, result: Result<RepositoryMap>) {
        self.task = None;
        self.pending_source = None;
        let pending_path = self.pending_path.take();
        let pending_inputs = self.pending_inputs.take();
        if self.cancelling || matches!(result, Err(Error::Cancelled)) {
            self.notice = Some(tr("Map read stopped. Previous results retained.").into());
        } else {
            match result {
                Ok(data) => {
                    let previous = self
                        .selected
                        .and_then(|i| self.data.as_ref()?.nodes.get(i))
                        .map(|n| n.key.clone());
                    // Modules: what was chosen carries over only to the same package.
                    let same_package = self.data.as_ref().is_some_and(|d| d.scope.package == data.scope.package);
                    let modules = data.kind == MapKind::Modules;
                    self.selected =
                        previous.clone().and_then(|key| data.nodes.iter().position(|n| n.key == key));
                    let first = self.data.is_none();
                    self.collapsed.retain(|key| {
                        data.nodes
                            .iter()
                            .position(|n| &n.key == key)
                            .is_some_and(|i| navigation::is_group(&data, i))
                    });
                    if self
                        .neighbor_anchor
                        .as_ref()
                        .is_some_and(|anchor| match anchor {
                            NeighborAnchor::Node(key) => !data.nodes.iter().any(|n| &n.key == key),
                            NeighborAnchor::Files(_) => true,
                        })
                    {
                        self.neighbor_anchor = None;
                    }
                    if data.kind == MapKind::Code {
                        self.code.renew(data.tip.as_ref());
                        self.alternate = (first || self.alternate) && data.nodes.iter().any(|n| n.kind == MapNodeKind::Crate);
                        if first {
                            // Folders open one at a time: start with every folder closed.
                            self.collapsed = (0..data.nodes.len())
                                .filter(|&i| navigation::is_group(&data, i))
                                .map(|i| data.nodes[i].key.clone())
                                .collect();
                        }
                    }
                    self.data = Some(Arc::new(data));
                    // The next visible frame rebuilds these caches. MCP must not
                    // observe indices from the prior snapshot in the meantime.
                    self.visible.clear();
                    self.diagram = None;
                    if !self.loading_more {
                        self.display_offset = 0;
                    }
                    self.positions.clear();
                    self.file_groups.clear();
                    self.projected_links.clear();
                    self.topology = None;
                    self.cell = None;
                    self.line = None;
                    self.loaded_inputs = pending_inputs;
                    self.loaded_refresh = self.load_refresh;
                    self.filter_key = None;
                    self.notice = None;
                    if !self.loading_more {
                        self.stale = false;
                    }
                    if let Some(path) = pending_path {
                        self.open_path(&path);
                    }
                    if modules {
                        let was_whole = self.whole && same_package;
                        self.start_modules(previous.filter(|_| same_package), was_whole);
                    }
                }
                Err(e) => self.error = Some(map_error(&e)),
            }
        }
        self.cancelling = false;
        self.loading_more = false;
    }
    pub fn running(&self) -> bool {
        self.task.is_some() || self.code.running() || self.reference.as_ref().is_some_and(ReferenceView::loading)
    }
    fn stop(&mut self) {
        self.code.stop();
        self.pending_source = None;
        self.leave_view();
    }
    fn leave_view(&mut self) {
        self.reference = None;
        if let Some(e) = &mut self.export {
            e.stop();
        }
        // Pinned transfers and code analysis can finish on their own page.
        // Only an explicit Stop should suppress a later background read.
        if self.pending_source.is_none() && let Some(t) = &self.task {
            t.cancel();
            self.cancelling = true;
            self.notice = Some(tr("Stopping map read…").into());
        }
    }
    fn load(
        &mut self,
        ctx: &Context,
        kind: MapKind,
        backend: Backend,
        repo: Repository,
        refresh: u64,
        read: MapRead,
    ) {
        let more = matches!(read, MapRead::More);
        if more && !self.can_more() {
            return;
        }
        if let Some(task) = self.task.take() {
            task.cancel();
        }
        self.reference = None;
        self.error = None;
        self.notice = None;
        self.cancelling = false;
        self.loading_more = more;
        self.pending_source = None;
        self.load_refresh = match read {
            MapRead::More => self.loaded_refresh,
            MapRead::Pinned { source, refresh } => {
                self.pending_source = Some(source);
                refresh
            }
            MapRead::Refresh => refresh,
        };
        self.pending_inputs = Some(self.inputs());
        let path = if self.path_scope.is_empty() {
            None
        } else {
            match RepoPath::new(self.path_scope.as_bytes().to_vec()) {
                Ok(p) => Some(p),
                Err(e) => {
                    self.error = Some(map_error(&e));
                    self.pending_source = None;
                    return;
                }
            }
        };
        let options = MapOptions {
            kind,
            revision: self.revision.clone(),
            all_branches: self.all_branches,
            since: if kind == MapKind::People {
                self.period.since()
            } else {
                None
            },
            base: self.base.clone(),
            path,
            page_size: MAP_COMMITS,
            package: if kind == MapKind::Modules { self.package.clone() } else { None },
        };
        let previous = more.then(|| self.data.clone().unwrap());
        let pin = self.pending_source.as_ref().and_then(|source| source.tip.clone());
        match crate::read_task::spawn(ctx, move |cancel| {
            backend.log.request(kind.operation(), |log| {
                let repo = repo.with_log(log.clone());
                if let Some(previous) = previous {
                    return repo.repository_map_more(&previous, &cancel);
                }
                repo.repository_map_at(&options, pin.as_ref(), &cancel)
            })
        }) {
            Ok(task) => self.task = Some(task),
            Err(e) => {
                self.pending_source = None;
                self.error = Some(map_error(&e));
            }
        }
    }
    fn inputs(&self) -> (String, String, String, bool, Period) {
        (
            self.revision.clone(),
            self.base.clone(),
            self.path_scope.clone(),
            self.all_branches,
            self.period,
        )
    }
    pub fn can_more(&self) -> bool {
        !self.running()
            && self.data.as_ref().is_some_and(|d| d.continuation.is_some())
            && self.loaded_inputs.as_ref() == Some(&self.inputs())
    }
    pub fn edge_kind(&self, kind: MapLinkKind) -> bool {
        match self.data.as_ref().map(|d| d.kind) {
            Some(MapKind::Code) => {
                if self.alternate {
                    kind == MapLinkKind::DependsOn
                } else {
                    matches!(kind, MapLinkKind::Contains | MapLinkKind::DependsOn)
                }
            }
            Some(MapKind::People) => {
                if self.alternate {
                    kind == MapLinkKind::SharedFiles
                } else {
                    kind == MapLinkKind::Changes
                }
            }
            Some(MapKind::Modules) => kind == MapLinkKind::DependsOn,
            _ => kind == MapLinkKind::Parent,
        }
    }
    /// Code → Folders at `path`: its folders open, the node selected.
    fn open_path(&mut self, path: &[u8]) {
        let Some(data) = self.data.clone() else {
            self.pending_path = Some(path.to_vec());
            return;
        };
        self.alternate = false;
        self.query.clear();
        self.neighbor_anchor = None;
        self.code.group = None;
        self.filter_key = None;
        let found = data.nodes.iter().position(|n| n.path.as_deref() == Some(path));
        let Some(found) = found else { return };
        // Open every folder on the way, and the folder itself.
        let mut prefix = Vec::new();
        for part in path.split(|b| *b == b'/') {
            if !prefix.is_empty() {
                prefix.push(b'/');
            }
            prefix.extend_from_slice(part);
            if let Some(n) = data.nodes.iter().find(|n| n.path.as_deref() == Some(&prefix[..])) {
                self.collapsed.remove(&n.key);
            }
        }
        self.selected = Some(found);
        self.focus = true;
    }
}
fn label(bytes: &[u8]) -> String {
    crate::tree::path_label(bytes)
}
fn map_error(e: &Error) -> String {
    match e {Error::Git{..}=>tr("Could not read the map's local Git objects. Check the revision and object availability, then refresh. Previous results retained.").into(),_=>user_error(e)}
}
impl Rocket {
    pub(crate) fn map_intent(&mut self, intent: MapIntent) {
        if let MapIntent::InspectCommit(id) = intent {
            if self.tab().is_some_and(|t| {
                t.commits()
                    .iter()
                    .chain(t.loaded_commits())
                    .any(|c| c.id == id)
            }) {
                self.dispatch(Intent::SelectCommit(id));
            } else {
                self.open_review(crate::reviews::Request {
                    commit: id,
                    path: None,
                    blame: false,
                });
            }
            return;
        }
        if let MapIntent::BrowseExport = intent {
            let current = self
                .tab()
                .and_then(|t| t.map.page().export.as_ref())
                .map(|e| e.dir.clone())
                .unwrap_or_default();
            self.browse(PickTarget::MapExportFolder, &current);
            return;
        }
        let Some(backend) = self.backend.clone() else {
            return;
        };
        let scope = self.submodule_fixture_root.clone();
        let Some(tab) = self.tabs.get_mut(self.active) else {
            return;
        };
        let Some(repo) = tab.snapshot.as_ref().map(|s| s.repository.clone()) else {
            return;
        };
        tab.view = View::Map;
        let mut load = false;
        let mut read = MapRead::Refresh;
        match intent {
            MapIntent::References { commit, item } => {
                let kind = tab.map.kind;
                let page = tab.map.page_mut();
                if let Some((path, sites)) = page.references_for(&commit, item) {
                    let snapshot = snapshot_of(page, kind).unwrap_or_default();
                    let mut view = ReferenceView::new(commit, sites.cloned().collect(), path.to_vec(), snapshot);
                    // The first opens at once; with several, the list stays beside it.
                    view.open(0, &self.context, backend.clone(), repo.clone());
                    page.reference = Some(view);
                }
            }
            MapIntent::SelectReference(index) => {
                if let Some(view) = &mut tab.map.page_mut().reference {
                    view.open(index, &self.context, backend.clone(), repo.clone());
                }
            }
            MapIntent::Open => load = tab.map.page().data.is_none() && !tab.map.page().running(),
            MapIntent::Load => {
                tab.map.page_mut().pending_path = None;
                load = true;
            }
            MapIntent::More => {
                load = true;
                read = MapRead::More;
            }
            MapIntent::Export => {
                let kind = tab.map.kind;
                let p = tab.map.page_mut();
                p.rebuild();
                if let Some(data) = &p.data {
                    let cancel = CancellationToken::new();
                    match p.mermaid_graph(data, &cancel).and_then(|g| Ok((g.source(data, &cancel)?, g.nodes().len(), g.edges().len()))) {
                        Ok((text, nodes, links)) => {
                            p.export = Some(export::Export::new(
                                text,
                                export::default_folder(scope.as_deref()),
                                kind,
                                p.alternate,
                                nodes,
                                links,
                            ))
                        }
                        Err(e) => p.error = Some(map_error(&e)),
                    }
                }
            }
            MapIntent::SaveExport => {
                if let Some(e) = &mut tab.map.page_mut().export {
                    e.save(&self.context, scope, backend.log.clone());
                }
            }
            MapIntent::BrowseExport | MapIntent::InspectCommit(_) => unreachable!(),
            MapIntent::CodeRead(read) => {
                let p = &mut tab.map.pages[index(MapKind::Code)];
                if let Some(tip) = p.data.as_ref().and_then(|d| d.tip.clone()) {
                    p.code.start(read, tip, &self.context, backend.clone(), repo.clone());
                }
            }
            MapIntent::ChangesBase => {
                let base = code_map::default_base(tab);
                let p = &mut tab.map.pages[index(MapKind::Code)];
                if p.code.base.trim().is_empty() {
                    p.code.base = base;
                }
            }
            MapIntent::Cancel => tab.map.page_mut().stop(),
            MapIntent::Switch(kind) => {
                tab.map.page_mut().leave_view();
                // Code returns to Modules when that is where it was left.
                tab.map.kind = if kind == MapKind::Code && tab.map.modules { MapKind::Modules } else { kind };
                load = tab.map.page().data.is_none() && !tab.map.page().running();
            }
            MapIntent::Modules(package) => {
                (load, read) = tab.map.switch_code(MapKind::Modules);
                let p = tab.map.page_mut();
                if let Some(folder) = package {
                    let requested = if p.pending_source.is_some() {
                        p.package.as_ref()
                    } else {
                        p.data.as_ref().and_then(|d| d.scope.package.as_ref())
                    };
                    load |= p.error.is_some() || requested != Some(&folder);
                    p.package = Some(folder);
                }
            }
            MapIntent::CodeView(packages) => {
                (load, read) = tab.map.switch_code(MapKind::Code);
                let p = tab.map.page_mut();
                // A view choice replaces any earlier Show folder request.
                p.pending_path = None;
                p.alternate = packages;
                p.filter_key = None;
                p.fit = true;
            }
            MapIntent::History(query) => {
                tab.map.page_mut().leave_view();
                tab.map.kind = MapKind::History;
                let p = tab.map.page_mut();
                p.query = query;
                p.filter_key = None;
                load = p.data.is_none();
            }
            MapIntent::People(query) => {
                tab.map.page_mut().leave_view();
                tab.map.kind = MapKind::People;
                let p = tab.map.page_mut();
                p.query = query;
                p.alternate = false;
                p.filter_key = None;
                load = p.data.is_none();
            }
            MapIntent::Code(path) => {
                (load, read) = tab.map.switch_code(MapKind::Code);
                let p = tab.map.page_mut();
                if load || p.pending_source.is_some() {
                    p.pending_path = Some(path);
                } else {
                    p.open_path(&path);
                }
            }
            MapIntent::Path(path, query) => {
                // The action belongs to the file or folder on screen, even if HEAD
                // has moved or the History page was last scoped to another branch.
                let origin = tab.map.page();
                let source = origin.data.clone().filter(|d| matches!(d.kind, MapKind::Code | MapKind::Modules));
                let refresh = origin.loaded_refresh;
                tab.map.page_mut().leave_view();
                tab.map.kind = MapKind::History;
                let p = tab.map.page_mut();
                if let Some(source) = source {
                    p.revision.clone_from(&source.scope.revision);
                    p.all_branches = false;
                    p.base.clear();
                    read = MapRead::Pinned { source, refresh };
                }
                p.path_scope = label(&path);
                p.show_scope = true;
                p.query = query;
                p.filter_key = None;
                load = true;
            }
        }
        if load {
            let kind = tab.map.kind;
            tab.map
                .page_mut()
                .load(&self.context, kind, backend, repo, tab.refresh_count, read);
        }
    }
    /// The map's Export dialog is open over the active repository.
    pub fn map_export_open(&self) -> bool {
        self.tab()
            .is_some_and(|t| t.view == View::Map && t.map.page().export.is_some())
    }
    pub(crate) fn map_export_folder_picked(&mut self, path: &std::path::Path) {
        if let Some(e) = self
            .tabs
            .get_mut(self.active)
            .and_then(|t| t.map.page_mut().export.as_mut())
        {
            e.dir = crate::views::display_path(path);
            e.error = None;
        }
    }
    pub(crate) fn poll_repository_map(&mut self, ctx: &Context) {
        for tab in &mut self.tabs {
            for p in &mut tab.map.pages {
                if let Some(e) = &mut p.export {
                    e.poll();
                    if e.running() {
                        ctx.request_repaint_after(std::time::Duration::from_millis(30));
                    }
                }
                if let Some(result) = p.task.as_mut().and_then(ReadTask::try_finish) {
                    p.finish(result);
                }
                if let Some(view) = &mut p.reference { view.poll(); }
                p.code.poll();
                if p.data.is_some() && p.loaded_refresh != tab.refresh_count {
                    p.stale = true;
                }
                if p.running() {
                    ctx.request_repaint_after(std::time::Duration::from_millis(30));
                }
            }
        }
    }
}
fn register(ui: &Ui, widgets: &mut HashMap<String, UiControl>, id: &str, r: &Response) {
    let rect = r.interact_rect.intersect(ui.clip_rect());
    if rect.is_positive() {
        widgets.insert(
            id.into(),
            UiControl {
                rect,
                enabled: r.enabled(),
            },
        );
    }
}
fn button(
    ui: &mut Ui,
    widgets: &mut HashMap<String, UiControl>,
    id: &str,
    text: &str,
    enabled: bool,
) -> bool {
    // The scope below gets only what is left of the row, and egui breaks the label to
    // fit it there ("Comm / its / here") instead of moving the button on. In a wrapping
    // row, start the next row first.
    if ui.layout().is_horizontal() && ui.layout().main_wrap() {
        room(ui, pages::button_width(ui, text, 0.));
    }
    // Paging and scope rows appear/disappear before other controls. Keep the
    // interaction ID independent of their allocation order, including while a
    // pointer press is in flight.
    let control_id = ui.make_persistent_id(("map-control", id));
    let r = ui
        .scope_builder(UiBuilder::new().scope_id(control_id), |ui| {
            ui.add_enabled(enabled, Button::new(text))
        })
        .inner;
    register(ui, widgets, id, &r);
    r.clicked()
}
/// In the wrapping toolbar, starts a new row when a control of this width would not
/// fit on the current one. A segmented control or chip is drawn as one block, which
/// egui's wrapping layout cannot move to the next row by itself.
fn room(ui: &mut Ui, width: f32) {
    // What is left of this row; available_width() is a whole row in a wrapping layout.
    let rest = ui.available_rect_before_wrap();
    if rest.width() < width && rest.left() > ui.max_rect().left() + 1. {
        ui.end_row();
    }
}
/// A label's width in the toolbar's 12.5 pt buttons.
fn text_width(ui: &Ui, text: &str) -> f32 {
    ui.painter()
        .layout_no_wrap(text.to_owned(), FontId::proportional(12.5), TEXT())
        .size()
        .x
}
/// A segmented control whose options keep their own automation names.
fn segments(
    ui: &mut Ui,
    widgets: &mut HashMap<String, UiControl>,
    items: &[(&str, bool, &str)],
) -> Option<usize> {
    // Each option is its label plus 10 points either side, 2 apart, in a framed row.
    let width = items.iter().map(|(t, _, _)| text_width(ui, t) + 20.).sum::<f32>()
        + 2. * items.len().saturating_sub(1) as f32
        + 6.;
    room(ui, width);
    let labels: Vec<(&str, bool)> = items.iter().map(|(t, on, _)| (*t, *on)).collect();
    let mut clicked = None;
    for (i, r) in pages::segments(ui, &labels).iter().enumerate() {
        register(ui, widgets, items[i].2, r);
        if r.clicked() {
            clicked = Some(i);
        }
    }
    clicked
}
fn chip(ui: &mut Ui, widgets: &mut HashMap<String, UiControl>, id: &str, text: &str, on: bool) -> bool {
    room(ui, text_width(ui, text) + 22.);
    let r = crate::activity_history::chip(ui, text, None, on, CONTROL);
    register(ui, widgets, id, &r);
    r.clicked()
}
/// Narrower than this, the map's toolbar and the reference view compact.
const COMPACT: f32 = 850.;
fn emit(out: &mut Vec<Intent>, intent: MapIntent) {
    out.push(Intent::Map(intent));
}
fn short(id: &ObjectId) -> &str {
    &id.as_str()[..8]
}
/// What the map was read from: the revision, or all branches.
fn snapshot_what(revision: &str, all_branches: bool, kind: MapKind) -> &str {
    if all_branches && kind.reads_commits() {
        tr("all branches")
    } else {
        revision
    }
}
/// What the header says about the snapshot on screen.
fn snapshot_line(s: &MapPage, kind: MapKind) -> String {
    if s.task.is_some() && let Some((revision, _, _, all_branches, _)) = &s.pending_inputs {
        return if s.cancelling {
            crate::i18n::tr("Stopping").into()
        } else {
            trf!("Reading {what}", what = snapshot_what(revision, *all_branches, kind))
        };
    }
    snapshot_of(s, kind).unwrap_or_else(|| tr("How the code, history and people in this repository connect").into())
}
/// "Snapshot of main · 1a2b3c4d" (and the commits read, where the map reads them) once
/// a snapshot is loaded. The reference view keeps these words while its file loads.
fn snapshot_of(s: &MapPage, kind: MapKind) -> Option<String> {
    let d = s.data.as_ref()?;
    let what = snapshot_what(&d.scope.revision, d.scope.all_branches, kind);
    // Read at a commit id: name that commit once, short, not the whole id and its start again.
    let id = |tip: &&ObjectId| {
        what.len() >= 7 && what.bytes().all(|b| b.is_ascii_hexdigit()) && tip.as_str().starts_with(&what.to_ascii_lowercase())
    };
    let mut line = match d.tip.as_ref().filter(id) {
        Some(tip) => trf!("Snapshot of {what}", what = short(tip)),
        None => {
            let mut line = trf!("Snapshot of {what}", what = what);
            if let Some(tip) = &d.tip {
                line.push_str(&format!(" · {}", short(tip)));
            }
            line
        }
    };
    if kind.reads_commits() {
        line.push_str(&format!(" · {}", trn!(d.scanned, "{n} commit", "{n} commits")));
    }
    Some(line)
}

/// What the Code page's Packages, Folders and Modules show, read from whichever page
/// has the snapshot's packages: counts for the buttons and the packages for the
/// Modules package button, each with whether its files are counted yet.
struct CodeViews {
    /// Cargo packages: the Packages view.
    packages: usize,
    folders: Option<usize>,
    /// Packages of the other languages Modules reads.
    others: usize,
    list: Vec<(ModulePackage, bool)>,
}
fn code_views(state: &State) -> CodeViews {
    let current = |d: &&Arc<RepositoryMap>| state.page().data.as_ref().is_none_or(|visible| visible.tip == d.tip);
    let code = state.pages[index(MapKind::Code)].data.as_ref().filter(current);
    let mut list: Vec<(ModulePackage, bool)> = state.pages[index(MapKind::Modules)]
        .data
        .as_ref()
        .filter(current)
        .map(|d| d.module_packages.iter().map(|p| (p.clone(), true)).collect())
        .unwrap_or_default();
    if list.is_empty() {
        // Before Modules has read anything: the Cargo packages Code found, their Rust
        // files not counted yet, and the other languages' packages it found by path.
        list = code.map_or_else(Vec::new, |d| {
            d.nodes
                .iter()
                .filter(|n| n.kind == MapNodeKind::Crate)
                .map(|n| {
                    let package = ModulePackage {
                        folder: modules::package_folder(n),
                        name: n.label.clone(),
                        language: ModuleLanguage::Rust,
                        dialect: None,
                        manifest: true,
                        files: 0,
                        node: None,
                    };
                    (package, false)
                })
                .chain(d.module_packages.iter().map(|p| (p.clone(), true)))
                .collect()
        });
    }
    // Modules can be refreshed independently. Until Code catches up only the
    // package counts are known for this commit.
    let packages = list.iter().filter(|(p, _)| p.language == ModuleLanguage::Rust).count();
    let folders = code.map(|d| d.nodes.iter().filter(|n| matches!(n.kind, MapNodeKind::Directory | MapNodeKind::Crate)).count());
    CodeViews { packages, folders, others: list.len() - packages, list }
}

pub(crate) fn view(
    ui: &mut Ui,
    tab: &mut Tab,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    ui.set_clip_rect(ui.clip_rect().intersect(ui.available_rect_before_wrap()));
    if let Some(reference) = &mut tab.map.page_mut().reference {
        if reference.show(ui, intents, widgets) { tab.map.page_mut().reference = None; }
        return;
    }
    let compact = ui.available_width() < COMPACT;
    let low = ui.available_height() < 420.;
    let kind = tab.map.kind;
    let branches = revision_choices(tab);
    let downloads = crate::preview_tab::downloads(tab);
    let views = code_views(&tab.map);
    let s = tab.map.page_mut();
    s.rebuild();
    let line = snapshot_line(s, kind);
    if low {
        Frame::new()
            .inner_margin(Margin::symmetric(12, 8))
            .show(ui, |ui| {
                ui.set_width(ui.available_width());
                ui.with_layout(Layout::right_to_left(Align::Center), |ui| {
                    header_actions(ui, s, kind, compact, intents, widgets);
                });
            });
    } else {
        pages::header_with(
            ui,
            |painter, tile| icon(painter, tile.shrink(11.), Icon::Map, BLUE()),
            crate::i18n::tr("Repository map"),
            &line,
            |ui| header_actions(ui, s, kind, compact, intents, widgets),
        );
    }
    toolbar(ui, &mut tab.map, compact, &branches, &views, intents, widgets);
    let mermaid = tab.map.mermaid && matches!(kind, MapKind::Code | MapKind::Modules);
    let s = tab.map.page_mut();
    strips(ui, s, kind, intents, widgets);
    s.rebuild();
    body(ui, s, kind, compact, mermaid, intents, widgets, downloads.as_ref());
    if s.export.is_some() {
        export::dialog(ui.ctx(), s, intents, widgets);
    }
}

/// Right to left: Export, Refresh (Stop while reading), the three maps.
fn header_actions(
    ui: &mut Ui,
    s: &mut MapPage,
    kind: MapKind,
    compact: bool,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    ui.spacing_mut().item_spacing.x = 8.0;
    let ready = s.data.is_some() && s.has_diagram_nodes() && !s.running();
    // A worded button like Insights' Export; greyed out, its tooltip says why. While a
    // read runs the old map still shows, so that case has its own reason.
    let why = if s.running() {
        tr("Export as Mermaid, once this read finishes")
    } else {
        tr("Export as Mermaid, once the map shows something")
    };
    let r = ui
        .add_enabled(ready, Button::new(tr("Export")))
        .on_hover_text(tr("Export as Mermaid"))
        .on_disabled_hover_text(why);
    register(ui, widgets, "map-export", &r);
    if r.clicked() {
        emit(intents, MapIntent::Export);
    }
    if s.running() {
        if button(
            ui,
            widgets,
            "map-cancel",
            if s.cancelling { crate::i18n::tr("Stopping") } else { crate::i18n::tr("Stop") },
            !s.cancelling,
        ) {
            emit(intents, MapIntent::Cancel);
        }
    } else if button(ui, widgets, "map-load", crate::i18n::tr("Refresh"), !s.revision.trim().is_empty()) {
        emit(intents, MapIntent::Load);
    }
    // Modules is a view of Code.
    let shown = if kind == MapKind::Modules { MapKind::Code } else { kind };
    let items = [
        (crate::i18n::tr("Code"), shown == MapKind::Code, "map-view-code"),
        (crate::i18n::tr("History"), shown == MapKind::History, "map-view-history"),
        (tr("People"), shown == MapKind::People, "map-view-people"),
    ];
    if let Some(i) = segments(ui, widgets, &items) {
        let next = [MapKind::Code, MapKind::History, MapKind::People][i];
        if next != shown {
            emit(intents, MapIntent::Switch(next));
        }
    }
    if compact {
        ui.add_space(4.0);
    }
}

fn toolbar(
    ui: &mut Ui,
    state: &mut State,
    compact: bool,
    branches: &[(String, bool)],
    views: &CodeViews,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    let margin = if compact { 12 } else { 24 };
    Frame::new()
        .inner_margin(Margin {
            left: margin,
            right: margin,
            top: 0,
            bottom: 10,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            // The revision keeps its own column on the right; everything else wraps
            // into rows beside it, so a narrow window never stacks the toolbar
            // over the map.
            let folders = state.kind == MapKind::Code && !state.page().alternate;
            let field = if compact { 110. } else { 150. };
            let right = field + if folders { 108. } else { 0. };
            ui.horizontal_top(|ui| {
                let left = (ui.available_width() - right - 12.).max(120.);
                ui.allocate_ui_with_layout(
                    vec2(left, CONTROL),
                    Layout::left_to_right(Align::Center).with_main_wrap(true),
                    |ui| {
                        ui.set_max_width(left);
                        ui.spacing_mut().item_spacing = vec2(8., 8.);
                        // Controls move to the next row instead of breaking their labels.
                        ui.style_mut().wrap_mode = Some(TextWrapMode::Extend);
                        controls(ui, state, compact, views, intents, widgets);
                    },
                );
                ui.with_layout(Layout::right_to_left(Align::Min), |ui| {
                    ui.spacing_mut().item_spacing.x = 8.;
                    let s = state.page_mut();
                    revision_picker(ui, s, branches, field, intents, widgets);
                    if folders
                        && button(
                            ui,
                            widgets,
                            "map-collapse-all",
                            if s.collapsed.is_empty() { tr("Collapse all") } else { tr("Expand all") },
                            s.data.is_some(),
                        )
                    {
                        if s.collapsed.is_empty() {
                            if let Some(d) = &s.data {
                                s.collapsed.extend(
                                    d.nodes
                                        .iter()
                                        .enumerate()
                                        .filter(|(i, _)| navigation::is_group(d, *i))
                                        .map(|(_, n)| n.key.clone()),
                                );
                            }
                        } else {
                            s.collapsed.clear();
                        }
                        s.display_offset = 0;
                        s.filter_key = None;
                    }
                });
            });
        });
}

/// Branches for the revision picker: the checked-out branch first, then the other
/// local branches, then remote-tracking ones. Symbolic refs such as origin/HEAD are
/// left out. The bool marks the checked-out branch.
fn revision_choices(tab: &Tab) -> Vec<(String, bool)> {
    let Some(snapshot) = &tab.snapshot else {
        return Vec::new();
    };
    let (mut local, remote): (Vec<_>, Vec<_>) = snapshot
        .branches
        .iter()
        .filter(|b| b.symbolic_target.is_none())
        .map(|b| (b.reference.starts_with(b"refs/heads/"), (short_ref(&b.reference), b.is_head)))
        .partition(|(local, _)| *local);
    // A stable sort keeps the rest in the order Git listed them.
    local.sort_by_key(|(_, (_, head))| !*head);
    local.into_iter().chain(remote).map(|(_, choice)| choice).collect()
}

/// The revision to map, on a button with a branch icon. Its list has HEAD and the
/// branches; the box above them takes any commit, branch or tag, and Enter maps it.
/// MCP controls: `map-revision-pick` (the button), `map-revision` (the box),
/// `map-revision-head` and `map-revision-branch-{i}`.
fn revision_picker(
    ui: &mut Ui,
    s: &mut MapPage,
    branches: &[(String, bool)],
    width: f32,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    let control_id = ui.make_persistent_id(("map-control", "map-revision-pick"));
    let r = ui
        .scope_builder(UiBuilder::new().scope_id(control_id), |ui| ui.add_sized([width, CONTROL], Button::new("")))
        .inner
        .on_hover_text(tr("The commit, branch or tag to map"));
    let rect = r.rect;
    let painter = ui.painter();
    icon(painter, Rect::from_center_size(pos2(rect.left() + 16., rect.center().y), vec2(14., 14.)), Icon::Branch, MUTED());
    icon(painter, Rect::from_center_size(pos2(rect.right() - 14., rect.center().y), vec2(12., 12.)), Icon::Chevron, FAINT());
    let empty = s.revision.trim().is_empty();
    let text = painter.layout_no_wrap(
        if empty { tr("Revision").to_owned() } else { s.revision.trim().to_owned() },
        FontId::proportional(12.5),
        if empty { FAINT() } else { TEXT() },
    );
    let room = Rect::from_min_max(pos2(rect.left() + 29., rect.top()), pos2(rect.right() - 24., rect.bottom()));
    painter.with_clip_rect(room.intersect(ui.clip_rect())).galley(
        pos2(room.left(), rect.center().y - text.size().y / 2.),
        text,
        TEXT(),
    );
    register(ui, widgets, "map-revision-pick", &r);
    Popup::menu(&r)
        // Clicking into the box must not close the list.
        .close_behavior(PopupCloseBehavior::CloseOnClickOutside)
        .width(300.)
        .show(|ui| {
            let field = ui.add(
                TextEdit::singleline(&mut s.revision)
                    .id_salt("map-revision")
                    .char_limit(4096)
                    .hint_text(crate::i18n::tr("Commit, branch or tag"))
                    .desired_width(f32::INFINITY),
            );
            register(ui, widgets, "map-revision", &field);
            if field.lost_focus() && ui.input(|i| i.key_pressed(Key::Enter)) && !s.revision.trim().is_empty() {
                emit(intents, MapIntent::Load);
                ui.close();
            }
            let checked_out = branches.iter().find(|(_, head)| *head).map_or(crate::i18n::tr("detached"), |(name, _)| name.as_str());
            let mut chosen = None;
            let row = |ui: &mut Ui, name: &str, detail: &str, on: bool| {
                let r = ui.add(Button::selectable(on, "").min_size(vec2(ui.available_width(), 28.)));
                ui.painter().text(pos2(r.rect.left() + 8., r.rect.center().y), Align2::LEFT_CENTER, name, FontId::proportional(12.5), TEXT());
                ui.painter().text(pos2(r.rect.right() - 8., r.rect.center().y), Align2::RIGHT_CENTER, detail, FontId::proportional(12.), FAINT());
                r
            };
            let r = row(ui, "HEAD", checked_out, s.revision.trim() == "HEAD");
            register(ui, widgets, "map-revision-head", &r);
            if r.clicked() {
                chosen = Some("HEAD".to_owned());
            }
            if !branches.is_empty() {
                ui.label(RichText::new(crate::i18n::tr("BRANCHES")).size(11.).color(FAINT()));
                ScrollArea::vertical().id_salt("map-revision-branches").max_height(260.).show(ui, |ui| {
                    for (i, (name, head)) in branches.iter().take(200).enumerate() {
                        let r = row(ui, name, if *head { crate::i18n::tr("checked out") } else { "" }, s.revision.trim() == name);
                        register(ui, widgets, &format!("map-revision-branch-{i}"), &r);
                        if r.clicked() {
                            chosen = Some(name.clone());
                        }
                    }
                });
            }
            ui.label(RichText::new(tr("Enter maps what you type.")).size(12.).color(FAINT()));
            if let Some(name) = chosen {
                s.revision = name;
                emit(intents, MapIntent::Load);
                ui.close();
            }
        });
}

/// Search, the view's modes and its filters, left to right.
fn controls(
    ui: &mut Ui,
    state: &mut State,
    compact: bool,
    views: &CodeViews,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    let kind = state.kind;
    let s = &mut state.pages[index(kind)];
    let hint = match kind {
        MapKind::Code => tr("Find a package, folder or file"),
        MapKind::History => tr("Find a commit, author or branch"),
        MapKind::People => tr("Find a person or folder"),
        MapKind::Modules => modules::Words::of(s).find(),
    };
    let search = if compact { 190. } else { 260. };
    room(ui, search);
    let r = pages::search_box(ui, &mut s.query, "map-search", hint, search);
    register(ui, widgets, "map-search", &r);
    if !s.query.is_empty() {
        room(ui, 26.);
        let r = crate::chrome::icon_button(ui, Icon::Close, true, false, 26.).on_hover_text(crate::i18n::tr("Clear search"));
        register(ui, widgets, "map-clear", &r);
        if r.clicked() {
            s.query.clear();
        }
    }
    match kind {
        MapKind::Code | MapKind::Modules => {
            let modules = kind == MapKind::Modules;
            if views.packages > 0 || views.others > 0 || modules {
                let a = trf!("Packages {count}", count = views.packages);
                let b = views.folders.map_or_else(|| tr("Folders").to_owned(), |count| trf!("Folders {count}", count = count));
                // Without a Cargo package there is no Packages view: Folders and Modules.
                let cargo = views.packages > 0;
                let mut items = Vec::new();
                if cargo {
                    items.push((a.as_str(), !modules && s.alternate, "map-mode-packages"));
                }
                items.push((b.as_str(), !modules && !s.alternate, "map-mode-folders"));
                items.push((tr("Modules"), modules, "map-mode-modules"));
                match segments(ui, widgets, &items).map(|i| if cargo { i } else { i + 1 }) {
                    Some(2) if !modules => emit(intents, MapIntent::Modules(None)),
                    Some(i @ (0 | 1)) if modules => emit(intents, MapIntent::CodeView(i == 0)),
                    Some(i @ (0 | 1)) => {
                        let alternate = i == 0;
                        if alternate != s.alternate {
                            s.alternate = alternate;
                            s.filter_key = None;
                            s.fit = true;
                        }
                    }
                    _ => {}
                }
            }
            let title = "Mermaid";
            room(ui, text_width(ui, title) + 22.);
            let toggle = crate::activity_history::chip(ui, title, None, state.mermaid, CONTROL)
                .on_hover_text(tr("Mermaid preview"));
            register(ui, widgets, "map-mermaid", &toggle);
            if toggle.clicked() { state.mermaid = !state.mermaid; }
            if modules {
                modules::package_picker(ui, s, &views.list, intents, widgets);
            } else if !s.alternate && s.data.is_some() {
                let before = s.code.colour;
                code_map::colour_menu(ui, s, widgets);
                if s.code.colour == code_map::Colour::Changes && before != s.code.colour && s.code.base.trim().is_empty() {
                    emit(intents, MapIntent::ChangesBase);
                }
            }
        }
        MapKind::History => {
            if let Some(i) = segments(
                ui,
                widgets,
                &[(tr("Branches & merges"), s.condensed, "map-mode-topology"), (tr("Every commit"), !s.condensed, "map-mode-commits")],
            ) {
                s.condensed = i == 0;
                s.alternate = false;
                s.filter_key = None;
            }
            scope_chips(ui, s, compact, intents, widgets);
        }
        MapKind::People => {
            if let Some(i) = segments(
                ui,
                widgets,
                &[(tr("Who works where"), !s.alternate, "map-mode-grid"), (tr("Shared files"), s.alternate, "map-mode-shared")],
            ) {
                let alternate = i == 1;
                if alternate != s.alternate {
                    s.alternate = alternate;
                    s.filter_key = None;
                    s.fit = true;
                }
            }
            let periods = [
                (tr("All time"), Period::All, "map-period-all"),
                (crate::i18n::tr("90 days"), Period::Days90, "map-period-90"),
                (crate::i18n::tr("30 days"), Period::Days30, "map-period-30"),
            ];
            let items: Vec<_> = periods.iter().map(|(t, p, id)| (*t, s.period == *p, *id)).collect();
            if let Some(i) = segments(ui, widgets, &items)
                && s.period != periods[i].1
            {
                s.period = periods[i].1;
                emit(intents, MapIntent::Load);
            }
            scope_chips(ui, s, compact, intents, widgets);
        }
    }
    // Modules' picture already shows only what the chosen module connects to.
    let graph = matches!(
        (kind, s.alternate, s.condensed),
        (MapKind::Code, _, _) | (MapKind::People, true, _) | (MapKind::History, _, false)
    );
    if graph && code_map::changed_only_chip(s) {
        // Changes: Changed only, in place of Connected only.
        room(ui, text_width(ui, tr("Changed only")) + 22.);
        let on = s.code.changed_only;
        let r = crate::activity_history::chip(ui, tr("Changed only"), None, on, CONTROL).on_hover_text(tr("Show the changed files, the files that use them and their folders"));
        register(ui, widgets, "map-changed-only", &r);
        if r.clicked() {
            s.code.changed_only = !on;
        }
    } else if graph {
        room(ui, text_width(ui, tr("Connected only")) + 22.);
        let on = s.neighbor_anchor.is_some();
        let enabled = s.selected.is_some() || s.folders_view() && s.code.group.is_some();
        let r = ui
            .add_enabled_ui(enabled || on, |ui| {
                crate::activity_history::chip(ui, tr("Connected only"), None, on, CONTROL)
            })
            .inner
            .on_hover_text(tr("Show the selection and what it connects to"));
        register(ui, widgets, "map-neighbors", &r);
        if r.clicked() {
            s.neighbors();
        }
    }
}

/// All branches, and the scope chips that open the scope row. A narrow window keeps
/// one: Path opens the same row, which has both fields.
fn scope_chips(
    ui: &mut Ui,
    s: &mut MapPage,
    compact: bool,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    if chip(ui, widgets, "map-all-branches", crate::i18n::tr("All branches"), s.all_branches) {
        s.all_branches = !s.all_branches;
        emit(intents, MapIntent::Load);
    }
    // The chips name the last part of a path and the start of a commit ID; the
    // scope row shows them whole.
    let path = match s.path_scope.rsplit(['/', '\\']).find(|p| !p.is_empty()) {
        Some(name) => trf!("Path: {name}", name = name),
        None => tr("Path: any").to_owned(),
    };
    if chip(ui, widgets, "map-scope", &path, !s.path_scope.is_empty()) {
        s.show_scope = !s.show_scope;
    }
    if compact && s.base.is_empty() {
        return;
    }
    let base = match s.base.trim() {
        "" => tr("Leave out: none").to_owned(),
        b if b.len() > 16 && b.bytes().all(|c| c.is_ascii_hexdigit()) => trf!("Leave out: {reference}", reference = &b[..12]),
        b => trf!("Leave out: {reference}", reference = b),
    };
    if chip(ui, widgets, "map-scope-base", &base, !s.base.is_empty()) {
        s.show_scope = !s.show_scope;
    }
}

/// The scope row and one-line notices under the toolbar.
fn strips(
    ui: &mut Ui,
    s: &mut MapPage,
    kind: MapKind,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
) {
    let compact = ui.available_width() < COMPACT;
    let margin = if compact { 12 } else { 24 };
    Frame::new()
        .inner_margin(Margin {
            left: margin,
            right: margin,
            top: 0,
            bottom: 0,
        })
        .show(ui, |ui| {
            ui.set_width(ui.available_width());
            ui.spacing_mut().item_spacing.y = 8.;
            if s.show_scope && kind.reads_commits() {
                ui.horizontal_wrapped(|ui| {
                    ui.label(RichText::new(crate::i18n::tr("Path")).color(HINT()));
                    let r = ui.add(
                        TextEdit::singleline(&mut s.path_scope)
                            .id_salt("map-path-scope")
                            .char_limit(4096)
                            .desired_width(220.)
                            .hint_text(tr("Literal file or folder path")),
                    );
                    register(ui, widgets, "map-path-scope", &r);
                    ui.label(RichText::new(tr("Leave out")).color(HINT()));
                    let r = ui.add(
                        TextEdit::singleline(&mut s.base)
                            .id_salt("map-base")
                            .char_limit(4096)
                            .desired_width(170.)
                            .hint_text(tr("Commit or branch")),
                    );
                    let r = r.on_hover_text(tr("Leave out commits this commit or branch already has"));
                    register(ui, widgets, "map-base", &r);
                    if button(ui, widgets, "map-apply-scope", crate::i18n::tr("Apply"), !s.revision.is_empty()) {
                        emit(intents, MapIntent::Load);
                    }
                });
                ui.add_space(2.);
            }
            if let Some(error) = s.error.clone() {
                if let Some(r) = pages::notice_strip(ui, RED(), &error, Some(crate::i18n::tr("Retry"))) {
                    register(ui, widgets, "map-retry", &r);
                    if r.clicked() {
                        emit(intents, MapIntent::Load);
                    }
                }
            } else if let Some(notice) = s.notice.clone() {
                pages::notice_strip(ui, HINT(), &notice, None);
            } else if s.stale
                && !s.running()
                && let Some(r) = pages::notice_strip(ui, BLUE(), tr("The repository changed since this map was read"), Some(crate::i18n::tr("Refresh")))
            {
                register(ui, widgets, "map-refresh-stale", &r);
                if r.clicked() {
                    emit(intents, MapIntent::Load);
                }
            }
            if let Some(d) = s.data.clone()
                && kind.reads_commits()
                && d.has_more
            {
                let text = trn!(d.scanned, "Showing the newest {n} commit", "Showing the newest {n} commits");
                let r = pages::notice_strip(ui, AMBER(), &text, Some(crate::i18n::tr("Load older")));
                if let Some(r) = r {
                    let enabled = s.can_more();
                    register(ui, widgets, "map-more", &r);
                    if enabled && r.clicked() {
                        emit(intents, MapIntent::More);
                    }
                }
            } else if s.data.as_ref().is_some_and(|d| d.limited) {
                pages::notice_strip(ui, AMBER(), tr("This map is partial. Narrow the scope to see the rest."), None);
            }
            // Branches & merges folds runs of commits and lists them all.
            if s.view_total > DISPLAY_NODES && !(kind == MapKind::History && s.condensed) {
                ui.horizontal(|ui| {
                    ui.label(
                        RichText::new(trf!(
                            "Nodes {start}–{end} of {total}",
                            start = s.display_offset + 1,
                            end = (s.display_offset + DISPLAY_NODES).min(s.view_total),
                            total = s.view_total
                        ))
                        .color(HINT()),
                    );
                    if button(ui, widgets, "map-previous-nodes", crate::i18n::tr("Previous"), s.display_offset > 0) {
                        s.display_offset = s.display_offset.saturating_sub(DISPLAY_NODES);
                        s.filter_key = None;
                    }
                    if button(
                        ui,
                        widgets,
                        "map-next-nodes",
                        crate::i18n::tr("Next"),
                        s.display_offset + DISPLAY_NODES < s.view_total,
                    ) {
                        s.display_offset += DISPLAY_NODES;
                        s.filter_key = None;
                    }
                });
            }
            ui.add_space(2.);
        });
}

#[allow(clippy::too_many_arguments)]
fn body(
    ui: &mut Ui,
    s: &mut MapPage,
    kind: MapKind,
    compact: bool,
    mermaid: bool,
    intents: &mut Vec<Intent>,
    widgets: &mut HashMap<String, UiControl>,
    // A preview's downloads, for the files a map at another revision needs.
    preview: Option<&crate::preview_tab::Downloads>,
) {
    let rect = ui.available_rect_before_wrap();
    let margin = if compact { 12. } else { 24. };
    let inner = Rect::from_min_max(
        rect.min + vec2(margin, 0.),
        rect.max - vec2(margin, if compact { 12. } else { 16. }),
    );
    if inner.height() < 60. || inner.width() < 120. {
        ui.allocate_rect(rect, Sense::hover());
        return;
    }
    let wide = !mermaid && !compact && s.data.is_some();
    let canvas = if wide {
        Rect::from_min_max(inner.min, pos2(inner.right() - DETAILS_WIDTH - 16., inner.bottom()))
    } else {
        inner
    };
    let covered = !mermaid && compact && s.show_details && s.data.is_some();
    ui.painter().rect(canvas, 8., VIEW_BG(), Stroke::new(1., CARD_STROKE()), StrokeKind::Inside);
    let content = canvas.shrink(1.);
    if kind == MapKind::Code && !s.alternate && let Some(tip) = s.data.as_ref().and_then(|d| d.tip.as_ref())
        && let Some(read) = code_map::wanted(s, tip) {
        emit(intents, MapIntent::CodeRead(read));
    }
    match kind {
        _ if mermaid => mermaid::canvas(ui, s, content, widgets),
        MapKind::History if s.condensed => lists::topology(ui, s, content, covered, widgets),
        MapKind::History => lists::commits(ui, s, content, covered, widgets),
        MapKind::People if !s.alternate => lists::grid(ui, s, content, covered, widgets),
        MapKind::Modules => modules::body(ui, s, content, covered, compact, intents, widgets),
        MapKind::Code if !s.alternate => code_map::canvas(ui, s, content, covered, intents, widgets),
        _ => drawing::canvas(ui, s, content, covered, widgets),
    }
    let downloading = s.running() && preview.is_some_and(|d| d.status.running);
    let failed = !s.running() && s.data.is_none() && s.error.is_some() && preview.is_some_and(|d| d.status.failure.is_some());
    if downloading || failed {
        ui.painter().rect_filled(content, 7., VIEW_BG());
        let mut card = ui.new_child(UiBuilder::new().max_rect(content).layout(Layout::top_down(Align::Center)));
        if downloading {
            let revision = s.revision.trim();
            let title = trf!("Downloading the files of {revision}", revision = revision.strip_prefix("refs/heads/").unwrap_or(revision));
            if let Some(true) = crate::preview_tab::downloading(&mut card, preview, &title, "map-download-stop", widgets) {
                emit(intents, MapIntent::Cancel);
            }
        } else if let Some(true) = crate::preview_tab::not_downloaded(&mut card, preview, "map-download-retry", widgets) {
            emit(intents, MapIntent::Load);
        }
    }
    if wide {
        let panel = Rect::from_min_max(pos2(inner.right() - DETAILS_WIDTH, inner.top()), inner.max);
        details::card(ui, s, kind, panel, false, intents, widgets);
    } else if covered {
        ui.painter().rect_filled(canvas, 8., Color32::from_black_alpha(90));
        let width = (canvas.width() - 40.).min(DETAILS_WIDTH);
        let panel = Rect::from_min_max(pos2(canvas.right() - width, canvas.top()), canvas.max);
        let backdrop = Rect::from_min_max(canvas.min, pos2(panel.left(), canvas.bottom()));
        if ui.interact(backdrop, ui.scope_id().with("map-backdrop"), Sense::click()).clicked() {
            s.show_details = false;
        }
        details::card(ui, s, kind, panel, true, intents, widgets);
    }
    ui.allocate_rect(rect, Sense::hover());
}
