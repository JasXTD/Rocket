//! Code → Modules: one package's modules (Rust, JavaScript or TypeScript, Python), a Go
//! module's or a Java or Kotlin project's packages, a C# project's namespaces, or a C or
//! C++ project's files. The list beside the picture names every one, most used first.
//! The picture puts the chosen one between those that use it and those it uses; a small
//! package can also be drawn whole, in layers.
use super::*;
use std::collections::{BTreeMap, BTreeSet};

/// What Modules calls the units it shows.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Noun {
    /// Rust, JavaScript and Python: modules in a package.
    Module,
    /// Go and Java: packages in a module or project.
    Package,
    /// C#: namespaces in a project.
    Namespace,
    /// C and C++: files in a project.
    File,
}

/// The words Modules uses for what it shows, by language: Rust, JavaScript and Python
/// have modules in a package; Go has packages in a module, Java packages in a project,
/// C# namespaces and C files.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct Words {
    pub language: ModuleLanguage,
    pub dialect: Option<Dialect>,
    includes_rust_assets: bool,
}
impl Words {
    pub fn new(language: ModuleLanguage, dialect: Option<Dialect>) -> Self {
        Self { language, dialect, includes_rust_assets: false }
    }
    pub fn of(s: &MapPage) -> Self {
        let info = s.units.as_ref().and_then(|u| u.info.as_ref());
        let language = info.map(|p| p.language).or(s.package.as_ref().map(|p| p.language)).unwrap_or_default();
        Self {
            includes_rust_assets: language == ModuleLanguage::Rust
                && s.units.as_ref().is_some_and(|u| u.root.is_some_and(|r| u.top.len() > u.children(r).len())),
            ..Self::new(language, info.and_then(|p| p.dialect))
        }
    }
    fn noun(self) -> Noun {
        match self.language {
            ModuleLanguage::Rust if self.includes_rust_assets => Noun::File,
            ModuleLanguage::Go | ModuleLanguage::Java => Noun::Package,
            ModuleLanguage::CSharp => Noun::Namespace,
            ModuleLanguage::C | ModuleLanguage::PowerShell | ModuleLanguage::Bash | ModuleLanguage::Lua | ModuleLanguage::GitHubActions | ModuleLanguage::HtmlCss => Noun::File,
            ModuleLanguage::Rust | ModuleLanguage::JavaScript | ModuleLanguage::Python => Noun::Module,
        }
    }
    pub fn find(self) -> &'static str {
        match self.noun() {
            Noun::Module => tr("Find a module"),
            Noun::Package => tr("Find a package"),
            Noun::Namespace => tr("Find a namespace"),
            Noun::File => tr("Find a file"),
        }
    }
    fn caption(self) -> &'static str {
        match self.noun() {
            Noun::Module => tr("MODULES"),
            Noun::Package => tr("PACKAGES"),
            Noun::Namespace => tr("NAMESPACES"),
            Noun::File => tr("FILES"),
        }
    }
    fn column(self) -> &'static str {
        match self.noun() {
            Noun::Module => tr("Module"),
            Noun::Package => crate::i18n::tr("Package"),
            Noun::Namespace => tr("Namespace"),
            Noun::File => crate::i18n::tr("File"),
        }
    }
    fn count(self, n: usize) -> String {
        match self.noun() {
            Noun::Module => trn!(n, "{n} module", "{n} modules"),
            Noun::Package => trn!(n, "{n} package", "{n} packages"),
            Noun::Namespace => trn!(n, "{n} namespace", "{n} namespaces"),
            Noun::File => trn!(n, "{n} file", "{n} files"),
        }
    }
    fn more(self, n: usize) -> String {
        match self.noun() {
            Noun::Module => trn!(n, "{n} more module", "{n} more modules"),
            Noun::Package => trn!(n, "{n} more package", "{n} more packages"),
            Noun::Namespace => trn!(n, "{n} more namespace", "{n} more namespaces"),
            Noun::File => trn!(n, "{n} more file", "{n} more files"),
        }
    }
    fn used_by(self, n: usize) -> String {
        match self.noun() {
            Noun::Module => trn!(n, "Used by {n} module", "Used by {n} modules"),
            Noun::Package => trn!(n, "Used by {n} package", "Used by {n} packages"),
            Noun::Namespace => trn!(n, "Used by {n} namespace", "Used by {n} namespaces"),
            Noun::File => trn!(n, "Used by {n} file", "Used by {n} files"),
        }
    }
    fn whole(self) -> &'static str {
        match (self.noun(), self.language) {
            (Noun::Module, _) | (_, ModuleLanguage::Rust) => tr("Whole package"),
            (Noun::Package, ModuleLanguage::Go) => tr("Whole module"),
            _ => tr("Whole project"),
        }
    }
    fn whole_hover(self) -> &'static str {
        match (self.noun(), self.language) {
            (Noun::Module, _) => tr("Every module of the package and how they connect"),
            (Noun::Package, ModuleLanguage::Go) => tr("Every package of the module and how they connect"),
            (Noun::Package, _) => tr("Every package of the project and how they connect"),
            (Noun::Namespace, _) => tr("Every namespace of the project and how they connect"),
            (Noun::File, _) => tr("Every file of the project and how they connect"),
        }
    }
    fn choose(self) -> &'static str {
        match self.noun() {
            Noun::Module => tr("Choose a module"),
            Noun::Package => tr("Choose a package"),
            Noun::Namespace => tr("Choose a namespace"),
            Noun::File => tr("Choose a file"),
        }
    }
    fn order_hover(self) -> &'static str {
        match self.noun() {
            Noun::Module => tr("Order the modules by how many use them, or by name"),
            Noun::Package => tr("Order the packages by how many use them, or by name"),
            Noun::Namespace => tr("Order the namespaces by how many use them, or by name"),
            Noun::File => tr("Order the files by how many use them, or by name"),
        }
    }
    fn none_match(self) -> &'static str {
        match self.noun() {
            Noun::Module => tr("No module matches"),
            Noun::Package => tr("No package matches"),
            Noun::Namespace => tr("No namespace matches"),
            Noun::File => tr("No file matches"),
        }
    }
    fn note(self, count: usize, order: &str) -> String {
        let count = pages::number_text(count);
        match self.noun() {
            Noun::Module => trf!("{count} modules, {order}", count = count, order = order),
            Noun::Package => trf!("{count} packages, {order}", count = count, order = order),
            Noun::Namespace => trf!("{count} namespaces, {order}", count = count, order = order),
            Noun::File => trf!("{count} files, {order}", count = count, order = order),
        }
    }
    fn too_many(self, count: usize) -> String {
        let count = pages::number_text(count);
        match self.noun() {
            Noun::Module => trf!("{count} modules are too many to draw at once. Choose one from the list", count = count),
            Noun::Package => trf!("{count} packages are too many to draw at once. Choose one from the list", count = count),
            Noun::Namespace => trf!("{count} namespaces are too many to draw at once. Choose one from the list", count = count),
            Noun::File => trf!("{count} files are too many to draw at once. Choose one from the list", count = count),
        }
    }
    pub fn legend(self, count: usize, links: usize) -> String {
        let (count, links) = (pages::number_text(count), pages::number_text(links));
        match self.noun() {
            Noun::Module => trf!("Modules {modules} · links {links} · arrows point to what is used", modules = count, links = links),
            Noun::Package => trf!("Packages {packages} · links {links} · arrows point to what is used", packages = count, links = links),
            Noun::Namespace => trf!("Namespaces {namespaces} · links {links} · arrows point to what is used", namespaces = count, links = links),
            Noun::File => trf!("Files {files} · links {links} · arrows point to what is used", files = count, links = links),
        }
    }
    /// "In this file", or for a Go or Java package (many files) "In this package", and a
    /// C# namespace "In this namespace".
    fn outline(self) -> &'static str {
        match self.noun() {
            Noun::Module | Noun::File => tr("IN THIS FILE"),
            Noun::Package => tr("IN THIS PACKAGE"),
            Noun::Namespace => tr("IN THIS NAMESPACE"),
        }
    }
    /// The units the package's facts count: "Modules", "Packages" or "Namespaces". None for
    /// C and C++, whose units are the files the Files fact already counts.
    fn units(self) -> Option<&'static str> {
        match self.noun() {
            Noun::Module => Some(tr("Modules")),
            Noun::Package => Some(tr("Packages")),
            Noun::Namespace => Some(tr("Namespaces")),
            Noun::File => None,
        }
    }
    /// What a package's source files are: "214 Rust files".
    pub fn files(self, n: usize) -> String {
        match (self.language, self.dialect) {
            (ModuleLanguage::Rust, _) => trn!(n, "{n} Rust file", "{n} Rust files"),
            (ModuleLanguage::JavaScript, Some(_)) => trn!(n, "{n} TypeScript file", "{n} TypeScript files"),
            (ModuleLanguage::JavaScript, None) => trn!(n, "{n} JavaScript file", "{n} JavaScript files"),
            (ModuleLanguage::Python, _) => trn!(n, "{n} Python file", "{n} Python files"),
            (ModuleLanguage::Go, _) => trn!(n, "{n} Go file", "{n} Go files"),
            (ModuleLanguage::Java, Some(_)) => trn!(n, "{n} Kotlin file", "{n} Kotlin files"),
            (ModuleLanguage::Java, None) => trn!(n, "{n} Java file", "{n} Java files"),
            (ModuleLanguage::C, Some(Dialect::ObjectiveC)) => trn!(n, "{n} Objective-C file", "{n} Objective-C files"),
            (ModuleLanguage::C, Some(Dialect::ObjectiveCpp)) => trn!(n, "{n} Objective-C++ file", "{n} Objective-C++ files"),
            (ModuleLanguage::C, Some(_)) => trn!(n, "{n} C++ file", "{n} C++ files"),
            (ModuleLanguage::C, None) => trn!(n, "{n} C file", "{n} C files"),
            (ModuleLanguage::CSharp, _) => trn!(n, "{n} C# file", "{n} C# files"),
            (ModuleLanguage::PowerShell, _) => trn!(n, "{n} PowerShell file", "{n} PowerShell files"),
            (ModuleLanguage::Bash, _) => trn!(n, "{n} Bash file", "{n} Bash files"),
            (ModuleLanguage::Lua, _) => trn!(n, "{n} Lua file", "{n} Lua files"),
            (ModuleLanguage::GitHubActions | ModuleLanguage::HtmlCss, _) => trn!(n, "{n} file", "{n} files"),
        }
    }
    /// The package's own name for itself: "TypeScript project · modules".
    pub fn package_kind(self, manifest: bool) -> &'static str {
        let second = self.dialect.is_some();
        match self.dialect {
            Some(Dialect::ObjectiveC) => return if manifest { tr("Objective-C project · files") } else { tr("Objective-C folder · files") },
            Some(Dialect::ObjectiveCpp) => return if manifest { tr("Objective-C++ project · files") } else { tr("Objective-C++ folder · files") },
            _ => {}
        }
        match (self.language, second, manifest) {
            (ModuleLanguage::Rust, ..) => tr("Cargo package · modules"),
            (ModuleLanguage::JavaScript, true, true) => tr("TypeScript project · modules"),
            (ModuleLanguage::JavaScript, true, false) => tr("TypeScript folder · modules"),
            (ModuleLanguage::JavaScript, false, true) => tr("JavaScript project · modules"),
            (ModuleLanguage::JavaScript, false, false) => tr("JavaScript folder · modules"),
            (ModuleLanguage::Python, _, true) => tr("Python package · modules"),
            (ModuleLanguage::Python, _, false) => tr("Python folder · modules"),
            (ModuleLanguage::Go, ..) => tr("Go module · packages"),
            (ModuleLanguage::Java, true, true) => tr("Kotlin project · packages"),
            (ModuleLanguage::Java, true, false) => tr("Kotlin folder · packages"),
            (ModuleLanguage::Java, false, true) => tr("Java project · packages"),
            (ModuleLanguage::Java, false, false) => tr("Java folder · packages"),
            (ModuleLanguage::C, true, true) => tr("C++ project · files"),
            (ModuleLanguage::C, true, false) => tr("C++ folder · files"),
            (ModuleLanguage::C, false, true) => tr("C project · files"),
            (ModuleLanguage::C, false, false) => tr("C folder · files"),
            (ModuleLanguage::CSharp, _, true) => tr("C# project · namespaces"),
            (ModuleLanguage::CSharp, _, false) => tr("C# folder · namespaces"),
            (ModuleLanguage::PowerShell, ..) => tr("PowerShell scripts"),
            (ModuleLanguage::Bash, ..) => tr("Bash scripts"),
            (ModuleLanguage::Lua, ..) => tr("Lua scripts"),
            (ModuleLanguage::GitHubActions, ..) => "GitHub Actions",
            (ModuleLanguage::HtmlCss, ..) => "HTML / CSS",
        }
    }
    /// The keyword a declaration is written with. A Java project mostly in Kotlin shows
    /// Kotlin's words.
    pub(super) fn keyword(self, kind: OutlineKind) -> &'static str {
        let kotlin = self.dialect == Some(Dialect::Kotlin);
        match (self.language, kind) {
            (ModuleLanguage::Python, OutlineKind::Function) => "def",
            (ModuleLanguage::Go, OutlineKind::Function) => "func",
            (ModuleLanguage::JavaScript | ModuleLanguage::C, OutlineKind::Function) => "function",
            (ModuleLanguage::Java, OutlineKind::Function) => "fun",
            (ModuleLanguage::Java, OutlineKind::Const) => "val",
            (ModuleLanguage::Java, OutlineKind::Type) => "typealias",
            (ModuleLanguage::Java, OutlineKind::Enum) if kotlin => "enum class",
            (ModuleLanguage::Java, OutlineKind::Annotation) if kotlin => "annotation class",
            (ModuleLanguage::C, OutlineKind::Macro) => "#define",
            (ModuleLanguage::C, OutlineKind::Type) => "typedef",
            (ModuleLanguage::C, OutlineKind::Var) => "extern",
            (ModuleLanguage::CSharp, OutlineKind::Type) => "delegate",
            (_, OutlineKind::Function) => "fn",
            (_, OutlineKind::Struct) => "struct",
            (_, OutlineKind::Enum) => "enum",
            (_, OutlineKind::Union) => "union",
            (_, OutlineKind::Trait) => "trait",
            (_, OutlineKind::Type) => "type",
            (_, OutlineKind::Const) => "const",
            (_, OutlineKind::Static) => "static",
            (_, OutlineKind::Macro) => "macro_rules!",
            (_, OutlineKind::Impl) => "impl",
            (_, OutlineKind::Class) => "class",
            (_, OutlineKind::Interface) => "interface",
            (_, OutlineKind::Let) => "let",
            (_, OutlineKind::Var) => "var",
            (_, OutlineKind::Record) => "record",
            (_, OutlineKind::Object) => "object",
            (_, OutlineKind::Annotation) => "@interface",
        }
    }
}
/// A language as the package button groups it.
pub(super) fn language_name(language: ModuleLanguage, dialect: Option<Dialect>) -> &'static str {
    match (language, dialect) {
        (ModuleLanguage::Rust, _) => "Rust",
        (ModuleLanguage::JavaScript, Some(_)) => "TypeScript",
        (ModuleLanguage::JavaScript, None) => "JavaScript",
        (ModuleLanguage::Python, _) => "Python",
        (ModuleLanguage::Go, _) => "Go",
        (ModuleLanguage::Java, Some(_)) => "Kotlin",
        (ModuleLanguage::Java, None) => "Java",
        (ModuleLanguage::C, Some(Dialect::ObjectiveC)) => "Objective-C",
        (ModuleLanguage::C, Some(Dialect::ObjectiveCpp)) => "Objective-C++",
        (ModuleLanguage::C, Some(_)) => "C++",
        (ModuleLanguage::C, None) => "C",
        (ModuleLanguage::CSharp, _) => "C#",
        (ModuleLanguage::PowerShell, _) => "PowerShell",
        (ModuleLanguage::Bash, _) => "Bash",
        (ModuleLanguage::Lua, _) => "Lua",
        (ModuleLanguage::GitHubActions, _) => "GitHub Actions",
        (ModuleLanguage::HtmlCss, _) => "HTML / CSS",
    }
}
/// A package's name; one at the top of the repository may have none.
pub(super) fn package_name(name: &[u8]) -> String {
    if name.is_empty() { tr("Top folder").to_owned() } else { label(name) }
}

/// Cards a side before the rest are counted on one card.
pub(super) const SIDE: usize = 8;
/// A package with this many top-level modules or fewer can be drawn whole.
pub(super) const WHOLE: usize = 40;
const LIST_WIDTH: f32 = 220.;
const LIST_ROW: f32 = 28.;
/// Columns and rows of the picture around one module, at 100% zoom.
const COLUMN: f32 = drawing::CARD.x + 64.;
const PITCH: f32 = drawing::CARD.y + 10.;
const CAPTION: f32 = 28.;
/// Outline rows Details shows before "N more".
const OUTLINE_ROWS: usize = 8;

/// Words drawn on the picture, translated where they are drawn.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum CaptionKind {
    UsedBy,
    Uses,
    NotConnected,
}
#[derive(Clone, Debug)]
pub struct Caption {
    pub at: Pos2,
    pub what: CaptionKind,
    pub count: usize,
}
/// Which side a "N more modules" card counts.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum More {
    Users,
    Uses,
}

/// The module tree of one read, worked out once per read.
pub(crate) struct Units {
    pub package: Option<usize>,
    /// The package as the package button lists it.
    pub info: Option<ModulePackage>,
    pub language: ModuleLanguage,
    pub root: Option<usize>,
    /// Each node's line from the crate root down to it (itself alone when outside it,
    /// and always in Go, whose packages stand alone).
    chains: Vec<Vec<usize>>,
    /// What the list shows inside each row: modules, and in Go packages and folders.
    children: HashMap<usize, Vec<usize>>,
    /// The row each node sits in, in the list.
    list_parent: Vec<Option<usize>>,
    /// The modules the package is made of at its top: the crate root's, those in no
    /// other module, or every Go package.
    pub top: Vec<usize>,
    /// The list's first rows: the top modules and the crate root, or in Go the packages
    /// and folders in no other folder.
    list_top: Vec<usize>,
    /// Modules that use each module, counted as Details lists them.
    pub used_by: HashMap<usize, usize>,
    /// A module with the modules inside it: files and lines.
    size: HashMap<usize, (usize, usize)>,
    /// Connections between the crate root's modules.
    pub top_links: usize,
}
/// One module beside the chosen one, and the names joining them.
pub(super) struct Neighbor {
    pub unit: usize,
    pub names: BTreeSet<Vec<u8>>,
}

impl Units {
    pub(super) fn new(data: &RepositoryMap) -> Self {
        let n = data.nodes.len();
        let module = |i: usize| data.nodes[i].kind == MapNodeKind::Module;
        // A Go folder that holds packages: a row in the list, never a card.
        let listed = |i: usize| module(i) || data.nodes[i].kind == MapNodeKind::Directory;
        let details = data.modules.as_ref();
        let language = details.map(|d| d.language).unwrap_or_default();
        let standalone = language.standalone();
        let mut parent = vec![None; n];
        let mut children: HashMap<usize, Vec<usize>> = HashMap::new();
        for e in data.links.iter().filter(|e| e.kind == MapLinkKind::Contains && listed(e.from) && listed(e.to)) {
            parent[e.to] = Some(e.from);
            children.entry(e.from).or_default().push(e.to);
        }
        let name = |i: &usize| label(&data.nodes[*i].label).to_lowercase();
        for list in children.values_mut() {
            list.sort_by_key(name);
        }
        let root = details.and_then(|d| d.root).filter(|&r| r < n);
        let parentless = |keep: &dyn Fn(usize) -> bool| -> Vec<usize> {
            let mut list: Vec<usize> = (0..n).filter(|&i| keep(i) && parent[i].is_none()).collect();
            list.sort_by_key(name);
            list
        };
        let (top, list_top) = match root {
            Some(r) => {
                let mut top = children.get(&r).cloned().unwrap_or_default();
                if language == ModuleLanguage::Rust {
                    top.extend(parentless(&|i| data.nodes[i].key.starts_with(b"asset:")));
                }
                let list = top.iter().copied().chain(Some(r)).collect();
                (top, list)
            }
            None if standalone => {
                let mut every: Vec<usize> = (0..n).filter(|&i| module(i)).collect();
                every.sort_by_key(name);
                (every, parentless(&listed))
            }
            None => {
                let top = parentless(&module);
                (top.clone(), top)
            }
        };
        let chains = (0..n)
            .map(|mut i| {
                let mut line = vec![i];
                if standalone {
                    return line;
                }
                while let Some(p) = parent[i] {
                    if line.len() > 64 {
                        break;
                    }
                    line.push(p);
                    i = p;
                }
                line.reverse();
                line
            })
            .collect();
        let package = details.map(|d| d.package).filter(|&p| p < n);
        let info = package.and_then(|p| data.module_packages.iter().find(|m| m.node == Some(p)).cloned());
        let mut units = Self {
            package,
            info,
            language,
            root,
            chains,
            children,
            list_parent: parent,
            top,
            list_top,
            used_by: HashMap::new(),
            size: HashMap::new(),
            top_links: 0,
        };
        // Sizes from the leaves up; a Go package holds only its own files.
        let modules: Vec<usize> = (0..n).filter(|&i| module(i)).collect();
        let mut order = modules.clone();
        order.sort_by_key(|&i| std::cmp::Reverse(units.depth(i)));
        for &i in &order {
            let own = (data.nodes[i].files, data.nodes[i].count);
            let inside = if Some(i) == units.root || standalone {
                (0, 0)
            } else {
                units.children.get(&i).map_or((0, 0), |kids| {
                    kids.iter().fold((0, 0), |sum, k| {
                        let (f, l) = units.size.get(k).copied().unwrap_or_default();
                        (sum.0 + f, sum.1 + l)
                    })
                })
            };
            units.size.insert(i, (own.0 + inside.0, own.1 + inside.1));
        }
        // Users of every module in one pass, counted as neighbors() lists them: a link
        // into a module or anything inside it, from outside it.
        let mut users: HashMap<usize, HashSet<usize>> = HashMap::new();
        for e in data.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn && e.to < n && e.from < n) {
            for &x in &units.chains[e.to] {
                if Some(x) == root && x != e.to || units.within(e.from, x) {
                    continue;
                }
                users.entry(x).or_default().insert(units.unit_of(e.from, x));
            }
        }
        for &i in &modules {
            units.used_by.insert(i, users.get(&i).map_or(0, HashSet::len));
        }
        let mut pairs = BTreeSet::new();
        for e in data.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn) {
            let (a, b) = (units.top_of(e.from), units.top_of(e.to));
            if a != b && Some(a) != root && Some(b) != root {
                pairs.insert((a, b));
            }
        }
        units.top_links = pairs.len();
        units
    }
    fn depth(&self, i: usize) -> usize {
        self.chains[i].len() - 1
    }
    /// The top-level module that holds `i`: under the crate root (the root for the root
    /// itself), or the first of its line when there is no root.
    fn top_of(&self, i: usize) -> usize {
        let chain = &self.chains[i];
        if self.root.is_some() { chain.get(1).copied().unwrap_or(chain[0]) } else { chain[0] }
    }
    /// What the picture shows for `f` beside `chosen`: an ancestor as itself, anything
    /// else as the module on its side of the nearest module they share.
    fn unit_of(&self, f: usize, chosen: usize) -> usize {
        let (theirs, ours) = (&self.chains[f], &self.chains[chosen]);
        // An embedded file belongs to no Rust module. Show its actual callers,
        // including two different modules under the same parent.
        if self.language == ModuleLanguage::Rust && theirs.first() != ours.first() { return f; }
        if ours.contains(&f) {
            return f;
        }
        let shared = theirs.iter().zip(ours).take_while(|(a, b)| a == b).count();
        theirs.get(shared).copied().unwrap_or(f)
    }
    /// Whether `x` is `chosen` or inside it. The crate root stands for its own file only.
    fn within(&self, x: usize, chosen: usize) -> bool {
        x == chosen || Some(chosen) != self.root && self.chains[x].contains(&chosen)
    }
    /// The rows that hold `i` in the list, nearest first.
    pub(super) fn list_ancestors(&self, i: usize) -> Vec<usize> {
        let mut out = Vec::new();
        let mut at = i;
        while let Some(p) = self.list_parent.get(at).copied().flatten() {
            if out.len() >= 64 {
                break;
            }
            out.push(p);
            at = p;
        }
        out
    }
    pub(super) fn children(&self, i: usize) -> &[usize] {
        self.children.get(&i).map(Vec::as_slice).unwrap_or_default()
    }
    pub(super) fn size(&self, i: usize) -> (usize, usize) {
        self.size.get(&i).copied().unwrap_or((1, 0))
    }
    /// The modules that use `chosen` and the ones it uses, most names first.
    pub(super) fn neighbors(&self, data: &RepositoryMap, chosen: usize) -> (Vec<Neighbor>, Vec<Neighbor>) {
        let mut users: BTreeMap<usize, BTreeSet<Vec<u8>>> = BTreeMap::new();
        let mut uses: BTreeMap<usize, BTreeSet<Vec<u8>>> = BTreeMap::new();
        for e in data.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn) {
            let (from, to) = (self.within(e.from, chosen), self.within(e.to, chosen));
            if from && !to {
                uses.entry(self.unit_of(e.to, chosen)).or_default().extend(e.evidence.iter().cloned());
            } else if to && !from {
                users.entry(self.unit_of(e.from, chosen)).or_default().extend(e.evidence.iter().cloned());
            }
        }
        let order = |map: BTreeMap<usize, BTreeSet<Vec<u8>>>| {
            let mut list: Vec<Neighbor> = map.into_iter().map(|(unit, names)| Neighbor { unit, names }).collect();
            list.sort_by(|a, b| {
                b.names
                    .len()
                    .cmp(&a.names.len())
                    .then_with(|| name(data, a.unit).to_lowercase().cmp(&name(data, b.unit).to_lowercase()))
            });
            list
        };
        (order(users), order(uses))
    }
}

/// A module as the map names it: its path in the crate or package (`style::tokens`,
/// `mime.text`, `net/http`), or the root's own name. A JavaScript file goes by its file
/// name, which the reader makes its path when two share one.
pub(super) fn name(data: &RepositoryMap, i: usize) -> String {
    let n = &data.nodes[i];
    // JavaScript and C files by their names, Java packages and C# namespaces by theirs below the part all share.
    let by_label = data.modules.as_ref().is_some_and(|m| matches!(m.language, ModuleLanguage::JavaScript | ModuleLanguage::C | ModuleLanguage::Java | ModuleLanguage::CSharp | ModuleLanguage::PowerShell | ModuleLanguage::Bash | ModuleLanguage::Lua | ModuleLanguage::GitHubActions | ModuleLanguage::HtmlCss));
    match n.key.strip_prefix(b"module:") {
        Some(path) if !path.is_empty() && !by_label => label(path),
        _ => label(&n.label),
    }
}
/// "2 files · 2,169 lines", or "1,251 lines" for one file.
pub(super) fn size_text(units: &Units, i: usize) -> String {
    let (files, lines) = units.size(i);
    if files == 1 && lines == 0 { return String::new(); } // Referenced file without a source read.
    let lines = trn!(lines, "{found} line", "{found} lines", found = pages::number_text(lines));
    if files > 1 {
        format!("{} · {lines}", trn!(files, "{n} file", "{n} files"))
    } else {
        lines
    }
}
/// Names in a short line: "PickTarget, pin_directory +1".
pub(super) fn names_text(names: &[&Vec<u8>], fits: usize) -> String {
    let shown: Vec<String> = names.iter().take(fits).map(|n| label(n)).collect();
    let mut text = shown.join(", ");
    if names.len() > fits {
        text.push_str(&format!(" +{}", names.len() - fits));
    }
    text
}

impl MapPage {
    /// The module tree for this read, built on first use.
    pub(super) fn units(&mut self) -> Option<Arc<Units>> {
        let data = self.data.as_ref()?;
        if data.kind != MapKind::Modules {
            return None;
        }
        if self.units.is_none() {
            self.units = Some(Arc::new(Units::new(data)));
        }
        self.units.clone()
    }
    /// After a read: keep what was chosen when the same package was read again, else
    /// start on the whole package when it can be drawn, or on the most used module.
    pub(super) fn start_modules(&mut self, previous: Option<Vec<u8>>, was_whole: bool) {
        self.units = None;
        let Some(units) = self.units() else { return };
        let data = self.data.clone().expect("modules data");
        self.package = data.scope.package.clone();
        self.expanded.retain(|key| data.nodes.iter().any(|n| &n.key == key));
        let kept = previous.and_then(|key| data.nodes.iter().position(|n| n.key == key && n.kind == MapNodeKind::Module));
        let small = units.top.len() <= WHOLE;
        if small && (was_whole || kept.is_none()) {
            self.whole = true;
            self.selected = None;
        } else {
            self.whole = false;
            self.selected = kept.or_else(|| most_used(&units).first().copied()).or(units.root);
        }
        self.list_jump = true;
    }
}
fn most_used(units: &Units) -> Vec<usize> {
    let mut list = units.top.clone();
    list.sort_by_key(|i| std::cmp::Reverse(units.used_by.get(i).copied().unwrap_or(0)));
    list
}

/// Visible cards, links, positions and captions for the picture.
pub(super) fn rebuild(s: &mut MapPage) {
    let key = (s.query.clone(), s.alternate, s.selected, s.whole);
    if s.filter_key.as_ref() == Some(&key) {
        return;
    }
    let Some(units) = s.units() else { return };
    let data = s.data.clone().expect("modules data");
    // Search picks the first module that matches when the chosen one doesn't.
    let query = s.query.to_lowercase();
    // Only when the search changes: a module chosen while it is on stays chosen.
    let searched = s.filter_key.as_ref().is_none_or(|key| key.0 != s.query);
    if searched && !query.is_empty() && !s.whole {
        // A Go folder that only holds packages is listed, never chosen.
        let matches = |i: usize| data.nodes[i].kind == MapNodeKind::Module && name(&data, i).to_lowercase().contains(&query);
        if !s.selected.is_some_and(matches) {
            let rows = rows(&data, &units, s, &query);
            if let Some(row) = rows.iter().find(|r| matches(r.node)) {
                s.selected = Some(row.node);
                s.list_jump = true;
            }
        }
    }
    s.filter_key = Some((s.query.clone(), s.alternate, s.selected, s.whole));
    s.diagram = None;
    s.positions = vec![Pos2::ZERO; data.nodes.len()];
    s.file_groups.clear();
    s.captions.clear();
    s.projected_links.clear();
    s.visible.clear();
    s.display_offset = 0;
    if s.whole {
        whole(s, &data, &units);
    } else if let Some(chosen) = s.selected.filter(|&i| data.nodes.get(i).is_some_and(|n| n.kind == MapNodeKind::Module)) {
        around(s, &data, &units, chosen);
    }
    s.view_total = s.visible.len();
    s.topology = None;
    s.fit = true;
}

/// The chosen module in the middle, its users on the left, what it uses on the right.
fn around(s: &mut MapPage, data: &RepositoryMap, units: &Units, chosen: usize) {
    let (users, uses) = units.neighbors(data, chosen);
    // A module that uses the chosen one and is used by it is drawn once, among the
    // users, with a connection each way; the captions still count it on both sides.
    let mutual: HashSet<usize> = users.iter().map(|n| n.unit).filter(|u| uses.iter().any(|n| n.unit == *u)).collect();
    let right: Vec<&Neighbor> = uses.iter().filter(|n| !mutual.contains(&n.unit)).collect();
    let left: Vec<&Neighbor> = users.iter().collect();
    let shown = |count: usize| count.min(SIDE) + usize::from(count > SIDE);
    let rows = shown(left.len()).max(shown(right.len())).max(1);
    let height = rows as f32 * PITCH - 10.;
    let top = |count: usize| CAPTION + (height - (count as f32 * PITCH - 10.)) / 2.;
    s.visible.push(chosen);
    s.positions[chosen] = pos2(COLUMN, CAPTION + (height - drawing::CARD.y) / 2.);
    for (list, total, x, side, what) in [(&left, users.len(), 0., More::Users, CaptionKind::UsedBy), (&right, uses.len(), 2. * COLUMN, More::Uses, CaptionKind::Uses)] {
        let y0 = top(shown(list.len()).max(1));
        s.captions.push(Caption {
            at: pos2(x, y0 - 24.),
            what,
            count: total,
        });
        for (k, n) in list.iter().take(SIDE).enumerate() {
            s.visible.push(n.unit);
            s.positions[n.unit] = pos2(x, y0 + k as f32 * PITCH);
        }
        if list.len() > SIDE {
            s.file_groups.push(FileGroup {
                folder: Some(chosen),
                files: list.len() - SIDE,
                about: String::new(),
                at: pos2(x, y0 + SIDE as f32 * PITCH),
                more: Some(side),
            });
        }
    }
    let shown: HashSet<usize> = s.visible.iter().copied().collect();
    for (list, incoming) in [(&users, true), (&uses, false)] {
        for n in list.iter().filter(|n| shown.contains(&n.unit)) {
            let (from, to) = if incoming { (n.unit, chosen) } else { (chosen, n.unit) };
            s.projected_links.push(MapLink {
                from,
                to,
                kind: MapLinkKind::DependsOn,
                weight: n.names.len(),
                evidence: n.names.iter().cloned().collect(),
            });
        }
    }
}

/// A small package's modules in layers: what a module uses sits below it. Modules with
/// no connection sit apart, under the rest.
fn whole(s: &mut MapPage, data: &RepositoryMap, units: &Units) {
    if units.top.len() > WHOLE {
        return;
    }
    let mut names: BTreeMap<(usize, usize), BTreeSet<Vec<u8>>> = BTreeMap::new();
    for e in data.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn) {
        let (a, b) = (units.top_of(e.from), units.top_of(e.to));
        if a != b && Some(a) != units.root && Some(b) != units.root {
            names.entry((a, b)).or_default().extend(e.evidence.iter().cloned());
        }
    }
    let linked: BTreeSet<usize> = names.keys().flat_map(|(a, b)| [*a, *b]).collect();
    let (connected, apart): (Vec<usize>, Vec<usize>) = units.top.iter().partition(|i| linked.contains(i));
    let edges: Vec<(usize, usize)> = names.keys().copied().collect();
    drawing::layers(data, &connected, &edges, &mut s.positions);
    wrap(&connected, &mut s.positions);
    let bottom = connected.iter().map(|&i| s.positions[i].y).fold(None, |m: Option<f32>, y| Some(m.map_or(y, |m| m.max(y))));
    if !apart.is_empty() {
        let y = bottom.map_or(CAPTION, |b| b + drawing::CARD.y + 76.);
        s.captions.push(Caption {
            at: pos2(0., y - 24.),
            what: CaptionKind::NotConnected,
            count: apart.len(),
        });
        for (k, &i) in apart.iter().enumerate() {
            let (row, column) = (k / ROW_CARDS, k % ROW_CARDS);
            s.positions[i] = pos2(column as f32 * (drawing::CARD.x + 26.), y + row as f32 * (drawing::CARD.y + 30.));
        }
    }
    s.visible = units.top.clone();
    s.projected_links = names
        .into_iter()
        .map(|((from, to), names)| MapLink {
            from,
            to,
            kind: MapLinkKind::DependsOn,
            weight: names.len(),
            evidence: names.into_iter().collect(),
        })
        .collect();
}

/// Cards a row of the whole package holds; a wider layer goes on to the next row, so a
/// package with many modules side by side still draws them large enough to read.
const ROW_CARDS: usize = 4;
fn wrap(nodes: &[usize], positions: &mut [Pos2]) {
    let mut layers: BTreeMap<i64, Vec<usize>> = BTreeMap::new();
    for &i in nodes {
        layers.entry(positions[i].y.round() as i64).or_default().push(i);
    }
    let step = drawing::CARD.x + 26.;
    let widest = layers.values().map(|l| l.len().min(ROW_CARDS)).max().unwrap_or(1) as f32;
    let mut y = 0.;
    for row in layers.values_mut() {
        row.sort_by(|a, b| positions[*a].x.total_cmp(&positions[*b].x));
        for chunk in row.chunks(ROW_CARDS) {
            let offset = (widest - chunk.len() as f32) * step / 2.;
            for (k, &i) in chunk.iter().enumerate() {
                positions[i] = pos2(offset + k as f32 * step, y);
            }
            y += drawing::CARD.y + 30.;
        }
        // Layers keep the wider gap between them that their connections run through.
        y += 46.;
    }
}

/// One row of the list.
pub(super) struct Row {
    pub node: usize,
    pub depth: usize,
    pub folder: bool,
    pub open: bool,
}
/// The list's rows: the crate root's modules, and the inside of open ones. A search
/// keeps a module that matches or holds one, and opens what holds one.
pub(super) fn rows(data: &RepositoryMap, units: &Units, s: &MapPage, query: &str) -> Vec<Row> {
    let matches = |i: usize| query.is_empty() || name(data, i).to_lowercase().contains(query);
    fn holds(units: &Units, i: usize, matches: &dyn Fn(usize) -> bool, depth: usize) -> bool {
        depth < 64 && units.children(i).iter().any(|&k| matches(k) || holds(units, k, matches, depth + 1))
    }
    // Every level in the list's order: most used first, or A to Z.
    fn sort(list: &mut [usize], data: &RepositoryMap, units: &Units, by_name: bool) {
        if by_name {
            list.sort_by_key(|&i| name(data, i).to_lowercase());
        } else {
            let used = |i: &usize| units.used_by.get(i).copied().unwrap_or(0);
            list.sort_by(|a, b| used(b).cmp(&used(a)).then_with(|| name(data, *a).to_lowercase().cmp(&name(data, *b).to_lowercase())));
        }
    }
    let mut top: Vec<usize> = units.list_top.clone();
    sort(&mut top, data, units, s.by_name);
    let mut out = Vec::new();
    #[allow(clippy::too_many_arguments)]
    fn add(out: &mut Vec<Row>, data: &RepositoryMap, units: &Units, s: &MapPage, i: usize, depth: usize, query: &str, matches: &dyn Fn(usize) -> bool) {
        // The crate root holds every module, so the list never opens it.
        let kids = if Some(i) == units.root { &[][..] } else { units.children(i) };
        let inside = !query.is_empty() && kids.iter().any(|&k| matches(k) || holds(units, k, matches, 1));
        if !matches(i) && !inside {
            return;
        }
        let open = !kids.is_empty() && (s.expanded.contains(&data.nodes[i].key) || inside);
        out.push(Row {
            node: i,
            depth,
            folder: !kids.is_empty(),
            open,
        });
        if open && depth < 32 {
            let mut kids = kids.to_vec();
            sort(&mut kids, data, units, s.by_name);
            for k in kids {
                add(out, data, units, s, k, depth + 1, query, matches);
            }
        }
    }
    for i in top {
        add(&mut out, data, units, s, i, 0, query, &matches);
    }
    out
}

/// What a click in the list changes, once the list is drawn.
enum Pick {
    Whole,
    Module(usize),
    Toggle(usize),
    Order,
}
fn apply(s: &mut MapPage, pick: Pick) {
    match pick {
        Pick::Whole => {
            s.whole = true;
            s.selected = None;
        }
        Pick::Module(i) => {
            s.whole = false;
            s.selected = Some(i);
            s.show_details = true;
        }
        Pick::Toggle(i) => {
            if let Some(key) = s.data.as_ref().map(|d| d.nodes[i].key.clone())
                && !s.expanded.remove(&key)
            {
                s.expanded.insert(key);
            }
        }
        Pick::Order => s.by_name = !s.by_name,
    }
}

/// The list in its own column, or folded into a button above the picture in a narrow
/// window; then the picture.
pub(super) fn body(ui: &mut Ui, s: &mut MapPage, rect: Rect, covered: bool, compact: bool, intents: &mut Vec<Intent>, widgets: &mut HashMap<String, UiControl>) {
    let Some(data) = s.data.clone() else {
        drawing::canvas(ui, s, rect, covered, widgets);
        return;
    };
    let Some(units) = s.units() else { return };
    let words = Words::of(s);
    if units.package.is_none() {
        let mut card = ui.new_child(UiBuilder::new().max_rect(rect).layout(Layout::top_down(Align::Center)));
        card.add_space((rect.height() / 2. - 52.).max(8.));
        icon(card.painter(), Rect::from_center_size(card.cursor().center_top() + vec2(0., 11.), vec2(22., 22.)), Icon::Braces, FAINT());
        card.add_space(28.);
        card.label(RichText::new(tr("No package to read in this snapshot")).font(semibold(14.)).color(TEXT()));
        card.label(RichText::new(tr("Modules reads Rust, JavaScript, TypeScript, Python, Go, Java, Kotlin, C, C++, Objective-C, Objective-C++, C#, Lua, HTML / CSS, GitHub Actions, PowerShell and Bash.")).color(MUTED()));
        card.add_space(6.);
        if button(&mut card, widgets, "map-modules-show-folders", crate::i18n::tr("Show folders"), !covered) {
            emit(intents, MapIntent::CodeView(false));
        }
        return;
    }
    let picture = if compact {
        let bar = Rect::from_min_max(rect.min, pos2(rect.right(), rect.top() + 46.));
        switcher(ui, s, &data, &units, bar, covered, widgets);
        Rect::from_min_max(pos2(rect.left(), bar.bottom()), rect.max)
    } else {
        let list = Rect::from_min_max(rect.min, pos2(rect.left() + LIST_WIDTH, rect.bottom()));
        ui.painter().with_clip_rect(rect).rect_filled(list, CornerRadius { nw: 7, sw: 7, ne: 0, se: 0 }, VIEW_PANEL());
        ui.painter().with_clip_rect(rect).vline(list.right(), list.y_range(), Stroke::new(1., CARD_STROKE()));
        let mut child = ui.new_child(UiBuilder::new().max_rect(list).layout(Layout::top_down(Align::Min)));
        child.set_clip_rect(list.intersect(ui.clip_rect()));
        if let Some(pick) = list_panel(&mut child, s, &data, &units, covered, widgets) {
            apply(s, pick);
        }
        Rect::from_min_max(pos2(list.right() + 1., rect.top()), rect.max)
    };
    // Only a Rust package needs a root file; the other languages' files stand alone.
    let root_missing = units.language == ModuleLanguage::Rust && units.root.is_none();
    if root_missing || s.whole && units.top.len() > WHOLE {
        let painter = ui.painter().with_clip_rect(picture);
        let text = if root_missing {
            tr("This package has no src/lib.rs or src/main.rs").to_owned()
        } else {
            words.too_many(units.top.len())
        };
        let galley = painter.layout(text, FontId::proportional(13.), MUTED(), (picture.width() - 48.).max(40.));
        painter.galley(picture.center() - galley.size() / 2., galley, MUTED());
        if !covered {
            register(ui, widgets, "map-canvas", &ui.interact(picture, ui.scope_id().with("map-modules-message"), Sense::hover()));
        }
        return;
    }
    drawing::canvas(ui, s, picture, covered, widgets);
}

/// The list: a header with the count and the order, Whole package, then the modules.
fn list_panel(ui: &mut Ui, s: &mut MapPage, data: &RepositoryMap, units: &Units, covered: bool, widgets: &mut HashMap<String, UiControl>) -> Option<Pick> {
    let mut pick = None;
    let words = Words::of(s);
    let width = ui.available_width();
    let (head, _) = ui.allocate_exact_size(vec2(width, 38.), Sense::hover());
    let painter = ui.painter().clone();
    let caption = painter.layout_no_wrap(words.caption().to_owned(), semibold(11.), HINT());
    let caption_width = caption.size().x;
    painter.galley(pos2(head.left() + 12., head.center().y - caption.size().y / 2.), caption, HINT());
    painter.text(
        pos2(head.left() + 18. + caption_width, head.center().y),
        Align2::LEFT_CENTER,
        pages::number_text(units.top.len()),
        FontId::proportional(12.),
        FAINT(),
    );
    let order = if s.by_name { tr("A to Z") } else { tr("Most used") };
    let order_rect = Rect::from_min_max(pos2(head.right() - 8. - text_width(ui, order) - 16., head.top() + 7.), pos2(head.right() - 8., head.bottom() - 7.));
    let r = ui
        .scope_builder(UiBuilder::new().max_rect(order_rect), |ui| {
            ui.add(Button::new(RichText::new(order).size(12.).color(MUTED())).frame(false).min_size(order_rect.size()))
        })
        .inner
        .on_hover_text(words.order_hover());
    register(ui, widgets, "map-module-order", &r);
    if r.clicked() && !covered {
        pick = Some(Pick::Order);
    }
    let (columns, _) = ui.allocate_exact_size(vec2(width, 20.), Sense::hover());
    painter.text(pos2(columns.left() + 26., columns.center().y), Align2::LEFT_CENTER, words.column(), FontId::proportional(11.), FAINT());
    painter.text(pos2(columns.right() - 12., columns.center().y), Align2::RIGHT_CENTER, tr("Used by"), FontId::proportional(11.), FAINT());
    painter.hline(columns.x_range(), columns.bottom() - 0.5, Stroke::new(1., CARD_STROKE()));
    // Always listed: a package too large to draw whole still shows its facts in Details.
    {
        let (r, response) = ui.allocate_exact_size(vec2(width, 32.), Sense::click());
        if s.whole {
            painter.rect_filled(r, 0., SELECTED());
            painter.rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 0., BLUE());
        } else if response.hovered() {
            painter.rect_filled(r, 0., HOVER());
        }
        icon(&painter, Rect::from_center_size(pos2(r.left() + 15., r.center().y), vec2(12., 12.)), Icon::Package, if s.whole { BLUE() } else { FAINT() });
        painter.text(pos2(r.left() + 30., r.center().y), Align2::LEFT_CENTER, words.whole(), if s.whole { semibold(13.) } else { FontId::proportional(13.) }, TEXT());
        painter.hline(r.x_range(), r.bottom() - 0.5, Stroke::new(1., CARD_STROKE()));
        let response = response.on_hover_text(words.whole_hover());
        register(ui, widgets, "map-module-whole", &response);
        if response.clicked() && !covered {
            pick = Some(Pick::Whole);
        }
    }
    let query = s.query.to_lowercase();
    let jump = std::mem::take(&mut s.list_jump);
    // To show the chosen module the list opens the rows that hold it.
    if jump && let Some(chosen) = s.selected {
        for row in units.list_ancestors(chosen) {
            s.expanded.insert(data.nodes[row].key.clone());
        }
    }
    let list = rows(data, units, s, &query);
    if list.is_empty() {
        ui.add_space(12.);
        ui.vertical_centered(|ui| ui.label(RichText::new(words.none_match()).size(12.5).color(HINT())));
        return pick;
    }
    let mut area = ScrollArea::vertical().id_salt("map-modules-list").auto_shrink([false, false]);
    if jump && let Some(at) = list.iter().position(|r| Some(r.node) == s.selected) {
        let view = ui.available_height();
        area = area.vertical_scroll_offset((at as f32 * LIST_ROW - view / 2. + LIST_ROW).max(0.));
    }
    let output = area.show_rows(ui, LIST_ROW, list.len(), |ui, range| {
        for row in &list[range] {
            let (r, response) = ui.allocate_exact_size(vec2(ui.available_width(), LIST_ROW), Sense::click());
            let painter = ui.painter();
            let on = Some(row.node) == s.selected && !s.whole;
            if on {
                painter.rect_filled(r, 0., SELECTED());
                painter.rect_filled(Rect::from_min_size(r.min, vec2(3., r.height())), 0., BLUE());
            } else if response.hovered() {
                painter.rect_filled(r, 0., HOVER());
            }
            let left = r.left() + 8. + row.depth as f32 * 16.;
            let twisty = Rect::from_center_size(pos2(left + 6., r.center().y), vec2(14., 14.));
            if row.folder {
                icon(painter, twisty.shrink(3.), if row.open { Icon::Chevron } else { Icon::ChevronRight }, FAINT());
            }
            let n = &data.nodes[row.node];
            // A Go folder that only holds packages has no count of its own.
            let folder_only = n.kind != MapNodeKind::Module;
            let count = units.used_by.get(&row.node).copied().unwrap_or(0);
            let count_text = if folder_only { String::new() } else { pages::number_text(count) };
            let count_galley = painter.layout_no_wrap(count_text, FontId::proportional(12.), if on { ACCENT_TEXT() } else { FAINT() });
            let count_x = r.right() - 12. - count_galley.size().x;
            let mut end = count_x - 8.;
            let test = n.detail == b"Test module";
            if test {
                let pill = painter.layout_no_wrap(tr("test").to_owned(), FontId::proportional(10.), MUTED());
                let rect = Rect::from_min_size(pos2(end - pill.size().x - 12., r.center().y - 8.), vec2(pill.size().x + 12., 16.));
                painter.rect_filled(rect, 8., HOVER());
                painter.galley(rect.center() - pill.size() / 2., pill, MUTED());
                end = rect.left() - 6.;
            }
            let font = if on { semibold(13.) } else { FontId::proportional(13.) };
            let mut job = text::LayoutJob::simple_singleline(label(&n.label), font, if row.depth > 0 && !on { MUTED() } else { TEXT() });
            job.wrap = text::TextWrapping::truncate_at_width((end - left - 16.).max(10.));
            let galley = painter.layout_job(job);
            painter.galley(pos2(left + 16., r.center().y - galley.size().y / 2.), galley, TEXT());
            painter.galley(pos2(count_x, r.center().y - 7.), count_galley, FAINT());
            let about = if folder_only { crate::i18n::tr("Folder").to_owned() } else { words.used_by(count) };
            let response = response.on_hover_text(format!("{}\n{about}", name(data, row.node)));
            register(ui, widgets, &format!("map-module-{}", row.node), &response);
            if row.folder {
                let toggle = ui.interact(twisty.expand(4.).intersect(r), ui.scope_id().with(("map-module-toggle", row.node)), Sense::click());
                register(ui, widgets, &format!("map-module-toggle-{}", row.node), &toggle);
                if toggle.clicked() && !covered {
                    pick = Some(Pick::Toggle(row.node));
                    continue;
                }
            }
            if response.clicked() && !covered {
                // A folder row opens and closes; there is nothing to put in the middle.
                pick = Some(if folder_only { Pick::Toggle(row.node) } else { Pick::Module(row.node) });
            }
        }
    });
    pages::region(widgets, "map-modules-list", output.inner_rect.intersect(ui.clip_rect()), !covered);
    pick
}

/// A narrow window's list: a button naming the chosen module that opens the list.
fn switcher(ui: &mut Ui, s: &mut MapPage, data: &RepositoryMap, units: &Units, bar: Rect, covered: bool, widgets: &mut HashMap<String, UiControl>) {
    let words = Words::of(s);
    let chosen = if s.whole {
        words.whole().to_owned()
    } else {
        s.selected.map(|i| name(data, i)).unwrap_or_default()
    };
    let used = s.selected.filter(|_| !s.whole).and_then(|i| units.used_by.get(&i).copied());
    let detail = used.map(|n| trf!("used by {count}", count = n)).unwrap_or_default();
    let width = (text_width(ui, &chosen) + text_width(ui, &detail) + 64.).clamp(140., (bar.width() - 24.).max(140.));
    let button_rect = Rect::from_min_size(bar.left_top() + vec2(12., 9.), vec2(width, CONTROL));
    let mut child = ui.new_child(UiBuilder::new().max_rect(bar).layout(Layout::left_to_right(Align::Center)));
    let r = child
        .scope_builder(UiBuilder::new().max_rect(button_rect).id_salt("map-module-switcher"), |ui| ui.add_enabled(!covered, Button::new("").min_size(button_rect.size())))
        .inner
        .on_hover_text(words.choose());
    let painter = ui.painter().with_clip_rect(bar);
    icon(&painter, Rect::from_center_size(pos2(r.rect.left() + 15., r.rect.center().y), vec2(13., 13.)), if s.whole { Icon::Package } else { Icon::Braces }, TEAL());
    let text = painter.layout_job(drawing::title_job(chosen, 1., (r.rect.width() - 72.).max(20.)));
    let text_size = text.size();
    painter.galley(pos2(r.rect.left() + 29., r.rect.center().y - text_size.y / 2.), text, TEXT());
    painter.text(pos2(r.rect.left() + 35. + text_size.x, r.rect.center().y), Align2::LEFT_CENTER, &detail, FontId::proportional(12.), FAINT());
    icon(&painter, Rect::from_center_size(pos2(r.rect.right() - 14., r.rect.center().y), vec2(11., 11.)), Icon::Chevron, FAINT());
    let order = if s.by_name { tr("A to Z") } else { tr("most used first") };
    let note = words.note(units.top.len(), order);
    if r.rect.right() + 12. + text_width(ui, &note) < bar.right() - 12. {
        painter.text(pos2(r.rect.right() + 12., r.rect.center().y), Align2::LEFT_CENTER, note, FontId::proportional(12.), FAINT());
    }
    register(ui, widgets, "map-module-switcher", &r);
    let mut pick = None;
    Popup::menu(&r).close_behavior(PopupCloseBehavior::CloseOnClickOutside).width(300.).show(|ui| {
        ui.set_max_height(340.);
        pick = list_panel(ui, s, data, units, covered, widgets);
        if matches!(pick, Some(Pick::Whole | Pick::Module(_))) {
            ui.close();
        }
    });
    if let Some(pick) = pick {
        apply(s, pick);
    }
}

/// The package button and its list of the snapshot's packages, grouped by language;
/// each package says how many of its language's files it has.
pub(super) fn package_picker(ui: &mut Ui, s: &MapPage, packages: &[(ModulePackage, bool)], intents: &mut Vec<Intent>, widgets: &mut HashMap<String, UiControl>) {
    let current = packages.iter().find(|(p, _)| s.package.as_ref() == Some(&p.reference()));
    let text = current.map_or_else(|| crate::i18n::tr("Package").to_owned(), |(p, _)| package_name(&p.name));
    let language = current.map(|(p, _)| language_name(p.language, p.dialect)).filter(|name| *name != text.as_str()).unwrap_or_default();
    let width = (text_width(ui, &text) + text_width(ui, language) + 64.).min(260.);
    room(ui, width);
    let control_id = ui.make_persistent_id(("map-control", "map-module-package"));
    let r = ui
        .scope_builder(UiBuilder::new().scope_id(control_id), |ui| ui.add_enabled(!packages.is_empty(), Button::new("").min_size(vec2(width, CONTROL))))
        .inner
        .on_hover_text(tr("The package to map"));
    let painter = ui.painter();
    icon(painter, Rect::from_center_size(pos2(r.rect.left() + 15., r.rect.center().y), vec2(13., 13.)), Icon::Package, TEAL());
    let clipped = painter.with_clip_rect(r.rect.shrink2(vec2(26., 0.)));
    let name = clipped.layout_no_wrap(text, FontId::proportional(12.5), TEXT());
    let name_width = name.size().x;
    clipped.galley(pos2(r.rect.left() + 28., r.rect.center().y - name.size().y / 2.), name, TEXT());
    clipped.text(pos2(r.rect.left() + 34. + name_width, r.rect.center().y), Align2::LEFT_CENTER, language, FontId::proportional(12.), FAINT());
    icon(painter, Rect::from_center_size(pos2(r.rect.right() - 13., r.rect.center().y), vec2(11., 11.)), Icon::Chevron, FAINT());
    register(ui, widgets, "map-module-package", &r);
    // As tall as its rows, up to the room below the button: egui sizes a new popup at 400 pt
    // unless the content asks for more.
    let room = (ui.ctx().content_rect().bottom() - r.rect.bottom() - 32.).clamp(220., 560.);
    let mut groups: Vec<(ModuleLanguage, Option<Dialect>)> = packages.iter().map(|(p, _)| (p.language, p.dialect)).collect();
    groups.sort();
    groups.dedup();
    let rows = packages.len() as f32 * (30. + ui.spacing().item_spacing.y) + groups.len() as f32 * 28.;
    Popup::menu(&r).width(320.).show(|ui| {
        ScrollArea::vertical().id_salt("map-module-packages").max_height(room).min_scrolled_height(rows.min(room)).show(ui, |ui| {
            // Grouped by language, each group in the order the read gave.
            let mut order: Vec<usize> = (0..packages.len()).collect();
            order.sort_by_key(|&i| (packages[i].0.language, packages[i].0.dialect));
            let mut group = None;
            for (k, (package, counted)) in order.into_iter().map(|k| (k, &packages[k])) {
                let language = language_name(package.language, package.dialect);
                if group != Some(language) {
                    ui.add_space(if group.is_none() { 2. } else { 6. });
                    group = Some(language);
                    ui.label(RichText::new(language.to_uppercase()).font(semibold(11.)).color(HINT()));
                }
                let on = s.package.as_ref() == Some(&package.reference());
                // Before Modules reads, a Cargo package's files are not counted yet.
                let usable = !*counted || package.files > 0;
                let r = ui.add_enabled(usable, Button::selectable(on, "").min_size(vec2(ui.available_width(), 30.)));
                let painter = ui.painter();
                icon(painter, Rect::from_center_size(pos2(r.rect.left() + 14., r.rect.center().y), vec2(13., 13.)), Icon::Package, if usable { TEAL() } else { FAINT() });
                let words = Words::new(package.language, package.dialect);
                let count = match (*counted, package.files) {
                    (false, _) => String::new(),
                    (true, 0) => tr("No Rust files").to_owned(),
                    (true, n) => words.files(n),
                };
                let count = painter.layout_no_wrap(count, FontId::proportional(12.), FAINT());
                let count_x = r.rect.right() - 10. - count.size().x;
                painter.galley(pos2(count_x, r.rect.center().y - count.size().y / 2.), count, FAINT());
                let mut job = text::LayoutJob::simple_singleline(package_name(&package.name), FontId::proportional(12.5), if usable { TEXT() } else { FAINT() });
                job.wrap = text::TextWrapping::truncate_at_width((count_x - r.rect.left() - 40.).max(20.));
                let galley = painter.layout_job(job);
                painter.galley(pos2(r.rect.left() + 30., r.rect.center().y - galley.size().y / 2.), galley, TEXT());
                let r = r.on_hover_text(if package.folder.is_empty() { tr("the top folder").to_owned() } else { label(&package.folder) });
                register(ui, widgets, &format!("map-module-package-{k}"), &r);
                if r.clicked() && !on {
                    emit(intents, MapIntent::Modules(Some(package.reference())));
                    ui.close();
                }
            }
        });
    });
}

/// The package's folder as the Modules read names it: a package at the top of the
/// repository is its Cargo.toml in Packages and Folders.
pub(super) fn package_folder(n: &MapNode) -> Vec<u8> {
    match n.path.as_deref() {
        Some(b"Cargo.toml") | None => Vec::new(),
        Some(path) => path.to_vec(),
    }
}

/// A module's card subtitle: its size in the middle and in the whole package, else
/// the names that join it to the chosen module.
pub(super) fn card_detail(s: &MapPage, data: &RepositoryMap, i: usize) -> String {
    let Some(units) = s.units.as_ref() else { return String::new() };
    if s.whole || s.selected == Some(i) {
        return size_text(units, i);
    }
    s.projected_links
        .iter()
        .find(|e| e.from == i || e.to == i)
        .map(|e| names_text(&e.evidence.iter().collect::<Vec<_>>(), 2))
        .unwrap_or_else(|| label(&data.nodes[i].detail))
}
/// "folder_browser uses 7 names from style", and the names.
pub(super) fn hover(s: &MapPage, data: &RepositoryMap, i: usize) -> String {
    if s.whole || s.selected == Some(i) {
        return format!("{}\n{}", name(data, i), card_detail(s, data, i));
    }
    let Some(e) = s.projected_links.iter().find(|e| e.from == i || e.to == i) else {
        return name(data, i);
    };
    let names: Vec<String> = e.evidence.iter().map(|n| label(n)).collect();
    let mut text = trn!(e.weight, "{user} uses {n} name from {module}", "{user} uses {n} names from {module}", user = name(data, e.from), module = name(data, e.to));
    text.push('\n');
    text.push_str(&names.join(", "));
    if e.weight > names.len() {
        text.push_str(&format!(" +{}", e.weight - names.len()));
    }
    text
}

/// What a "N more modules" card says.
pub(super) fn more_text(s: &MapPage, group: &FileGroup) -> (String, String) {
    (Words::of(s).more(group.files), tr("listed in Details").into())
}
pub(super) fn caption_text(c: &Caption) -> String {
    let title = match c.what {
        CaptionKind::UsedBy => tr("USED BY"),
        CaptionKind::Uses => tr("USES"),
        CaptionKind::NotConnected => tr("NOT CONNECTED"),
    };
    format!("{title}  {}", pages::number_text(c.count))
}

// ---- Details -------------------------------------------------------------------

/// Details for one module: its file and size, what is in the file, what it uses and
/// what uses it.
pub(super) fn module_details(ui: &mut Ui, s: &MapPage, data: &RepositoryMap, i: usize, select: &mut Option<usize>, intents: &mut Vec<Intent>, widgets: &mut HashMap<String, UiControl>) {
    let Some(units) = s.units.clone() else { return };
    let words = Words::of(s);
    let n = &data.nodes[i];
    let file = n.path.clone().unwrap_or_default();
    // A JavaScript folder, a Go or Java package and a C# namespace stand for a folder, not one file.
    let is_folder = matches!(n.detail.as_slice(), b"Folder" | b"Go package" | b"Java package" | b"C# namespace");
    let (users, uses) = units.neighbors(data, i);
    let what = if is_folder { crate::i18n::tr("Folder") } else { crate::i18n::tr("File") };
    details::fact_mono(ui, what, &label(&file));
    let size = size_text(&units, i);
    if !size.is_empty() { details::fact(ui, tr("Size"), &size); }
    let count = |n: usize| if n == 0 { tr("None").to_owned() } else { words.count(n) };
    details::fact(ui, tr("Uses"), &count(uses.len()));
    details::fact(ui, tr("Used by"), &count(users.len()));
    details::actions(ui, |ui| {
        let folder = if is_folder { file.clone() } else { file.rsplitn(2, |b| *b == b'/').nth(1).unwrap_or_default().to_vec() };
        if button(ui, widgets, "map-show-folder", tr("Show folder"), !folder.is_empty()) {
            emit(intents, MapIntent::Code(folder));
        }
        if button(ui, widgets, "map-history", tr("Commits here"), !file.is_empty()) {
            emit(intents, MapIntent::Path(file.clone(), String::new()));
        }
    });
    if let Some(outline) = data.modules.as_ref().and_then(|d| d.outline.get(&i)) {
        outline_section(ui, data, i, outline, words, widgets);
    }
    for (title, list, id, image) in [(tr("USES"), &uses, "map-module-section-uses", Icon::ArrowDown), (tr("USED BY"), &users, "map-module-section-used-by", Icon::ArrowUp)] {
        if list.is_empty() {
            continue;
        }
        if !section(ui, title, list.len(), id, false, widgets) {
            continue;
        }
        for (k, nb) in list.iter().take(100).enumerate() {
            let names: Vec<&Vec<u8>> = nb.names.iter().collect();
            let hover = format!("{}\n{}", name(data, nb.unit), names_text(&names, 12));
            if details::row(ui, widgets, &format!("{id}-{k}"), image, BLUE(), &name(data, nb.unit), &pages::number_text(nb.names.len()), false, &hover) {
                *select = Some(nb.unit);
            }
        }
        details::more(ui, list.len().min(100), list.len());
    }
    // What the file imports from outside the package: other crates, npm, PyPI, Go modules.
    let outside = data.modules.as_ref().and_then(|d| d.outside.get(&i)).map(Vec::as_slice).unwrap_or_default();
    if !outside.is_empty() && section(ui, tr("OUTSIDE"), outside.len(), "map-module-section-outside", false, widgets) {
        for (k, what) in outside.iter().take(100).enumerate() {
            details::row(ui, widgets, &format!("map-module-outside-{k}"), Icon::External, MUTED(), &label(what), "", false, "");
        }
        details::more(ui, outside.len().min(100), outside.len());
    }
}

/// Where a folded section keeps whether it is open, in egui's memory.
fn section_key(id: &str) -> Id {
    Id::unique(("map-module-section", id))
}
/// A folded section heading; true while it is open.
fn section(ui: &mut Ui, title: &str, count: usize, id: &str, open_at_first: bool, widgets: &mut HashMap<String, UiControl>) -> bool {
    ui.add_space(6.);
    let key = section_key(id);
    let open = ui.data(|d| d.get_temp::<bool>(key)).unwrap_or(open_at_first);
    let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::click());
    let painter = ui.painter();
    if response.hovered() {
        painter.rect_filled(rect, 5., HOVER());
    }
    icon(painter, Rect::from_center_size(pos2(rect.left() + 6., rect.center().y), vec2(9., 9.)), if open { Icon::Chevron } else { Icon::ChevronRight }, FAINT());
    painter.text(pos2(rect.left() + 16., rect.center().y), Align2::LEFT_CENTER, title, semibold(11.), HINT());
    painter.text(rect.right_center() - vec2(4., 0.), Align2::RIGHT_CENTER, pages::number_text(count), FontId::proportional(11.5), FAINT());
    register(ui, widgets, id, &response);
    if response.clicked() {
        ui.data_mut(|d| d.insert_temp(key, !open));
    }
    open != response.clicked()
}
/// A "N more modules" card opens the Details section that lists them all.
pub(super) fn open_section(ctx: &Context, more: More) {
    let id = match more {
        More::Users => "map-module-section-used-by",
        More::Uses => "map-module-section-uses",
    };
    ctx.data_mut(|d| d.insert_temp(section_key(id), true));
}

/// "In this file" ("In this package" in Go): exported items first, each type or class
/// with its own functions counted.
fn outline_section(ui: &mut Ui, data: &RepositoryMap, i: usize, outline: &[OutlineItem], words: Words, widgets: &mut HashMap<String, UiControl>) {
    let inherent: HashMap<&[u8], usize> = outline.iter().filter(|o| o.kind == OutlineKind::Impl && o.of_trait.is_none()).fold(HashMap::new(), |mut m, o| {
        *m.entry(o.name.as_slice()).or_default() += o.functions;
        m
    });
    let declared: HashSet<&[u8]> = outline.iter().filter(|o| o.kind != OutlineKind::Impl).map(|o| o.name.as_slice()).collect();
    let mut shown: Vec<&OutlineItem> = outline
        .iter()
        .filter(|o| match o.kind {
            // Trait impls are left out; an inherent impl counts on its type's row.
            OutlineKind::Impl => o.of_trait.is_none() && !declared.contains(o.name.as_slice()),
            _ => true,
        })
        .collect();
    shown.sort_by_key(|o| !o.exported);
    if shown.is_empty() {
        return;
    }
    if !section(ui, words.outline(), shown.len(), "map-module-section-outline", true, widgets) {
        return;
    }
    let all_key = ui.make_persistent_id(("map-outline-all", data.nodes[i].key.clone()));
    let all = ui.data(|d| d.get_temp::<bool>(all_key)).unwrap_or(false);
    let limit = if all { shown.len().min(400) } else { OUTLINE_ROWS };
    for (k, o) in shown.iter().take(limit).enumerate() {
        let keyword = words.keyword(o.kind);
        // Rust counts an impl block's functions on its type; a class or Go type its own.
        let functions = if o.kind == OutlineKind::Impl { o.functions } else { inherent.get(o.name.as_slice()).copied().unwrap_or(0) + o.functions };
        let (rect, response) = ui.allocate_exact_size(vec2(ui.available_width(), 24.), Sense::hover());
        let painter = ui.painter();
        let mut job = text::LayoutJob::default();
        let mono = |size: f32| FontId::monospace(size);
        if !o.visibility.is_empty() {
            job.append(&format!("{} ", label(&o.visibility)), 0., TextFormat::simple(mono(12.), SYNTAX_KEYWORD()));
        }
        job.append(&format!("{keyword} "), 0., TextFormat::simple(mono(12.), SYNTAX_KEYWORD()));
        job.append(&label(&o.name), 0., TextFormat::simple(mono(12.), TEXT()));
        let mut end = rect.right() - 6.;
        if functions > 0 {
            let galley = painter.layout_no_wrap(trn!(functions, "{n} function", "{n} functions"), FontId::proportional(12.), HINT());
            end -= galley.size().x;
            painter.galley(pos2(end, rect.center().y - galley.size().y / 2.), galley, HINT());
            end -= 8.;
        }
        job.wrap = text::TextWrapping::truncate_at_width((end - rect.left() - 6.).max(10.));
        let galley = painter.layout_job(job);
        painter.galley(pos2(rect.left() + 6., rect.center().y - galley.size().y / 2.), galley, TEXT());
        register(ui, widgets, &format!("map-outline-{k}"), &response);
    }
    if shown.len() > limit {
        let r = ui.add(Button::new(RichText::new(trf!("{count} more", count = pages::number_text(shown.len() - limit))).size(12.).color(ACCENT_TEXT())).frame(false));
        register(ui, widgets, "map-outline-more", &r);
        if r.clicked() {
            ui.data_mut(|d| d.insert_temp(all_key, true));
        }
    }
}

/// Details for the whole package: its folder and counts, the most used modules, those
/// with no connection and the files no module is read from.
pub(super) fn package_details(ui: &mut Ui, s: &MapPage, data: &RepositoryMap, select: &mut Option<usize>, intents: &mut Vec<Intent>, widgets: &mut HashMap<String, UiControl>) {
    let Some(units) = s.units.clone() else { return };
    let Some(package) = units.package else { return };
    let words = Words::of(s);
    let n = &data.nodes[package];
    let folder = n.path.clone().unwrap_or_default();
    details::fact_mono(ui, crate::i18n::tr("Folder"), &if folder.is_empty() { tr("the top folder").to_owned() } else { label(&folder) });
    details::fact(ui, crate::i18n::tr("Files"), &words.files(n.count));
    if let Some(what) = words.units() {
        details::fact(ui, what, &pages::number_text(units.top.len()));
    }
    details::fact(ui, tr("Links"), &pages::number_text(units.top_links));
    details::actions(ui, |ui| {
        if button(ui, widgets, "map-show-folders", crate::i18n::tr("Show folders"), true) {
            emit(intents, MapIntent::Code(folder.clone()));
        }
        if button(ui, widgets, "map-history", tr("Commits here"), !folder.is_empty()) {
            emit(intents, MapIntent::Path(folder.clone(), String::new()));
        }
    });
    let unlinked = data.modules.as_ref().map(|d| d.unlinked.as_slice()).unwrap_or_default();
    if !unlinked.is_empty() {
        ui.add_space(4.);
        pages::notice_strip(ui, AMBER(), &trn!(unlinked.len(), "{n} file is not linked", "{n} files are not linked"), None);
    }
    let used: Vec<usize> = most_used(&units).into_iter().filter(|i| units.used_by.get(i).copied().unwrap_or(0) > 0).collect();
    if !used.is_empty() {
        details::section(ui, tr("MOST USED"), used.len());
        for (k, &i) in used.iter().take(5).enumerate() {
            let count = trf!("used by {count}", count = pages::number_text(units.used_by.get(&i).copied().unwrap_or(0)));
            if details::row(ui, widgets, &format!("map-module-most-{k}"), Icon::Braces, TEAL(), &name(data, i), &count, false, "") {
                *select = Some(i);
            }
        }
        details::more(ui, used.len().min(5), used.len());
    }
    let mut connected = HashSet::new();
    for e in data.links.iter().filter(|e| e.kind == MapLinkKind::DependsOn) {
        let (a, b) = (units.top_of(e.from), units.top_of(e.to));
        if a != b {
            connected.extend([a, b]);
        }
    }
    let apart: Vec<usize> = units.top.iter().copied().filter(|i| !connected.contains(i)).collect();
    if !apart.is_empty() {
        details::section(ui, tr("NOT CONNECTED"), apart.len());
        for (k, &i) in apart.iter().take(100).enumerate() {
            if details::row(ui, widgets, &format!("map-module-apart-{k}"), Icon::Braces, TEAL(), &name(data, i), "", false, "") {
                *select = Some(i);
            }
        }
        details::more(ui, apart.len().min(100), apart.len());
    }
    // What the package imports from outside, by how many of its modules import it.
    let mut outside: BTreeMap<&[u8], usize> = BTreeMap::new();
    for names in data.modules.as_ref().map(|d| d.outside.values()).into_iter().flatten() {
        for name in names {
            *outside.entry(name.as_slice()).or_default() += 1;
        }
    }
    if !outside.is_empty() {
        let mut list: Vec<(&[u8], usize)> = outside.into_iter().collect();
        list.sort_by(|a, b| b.1.cmp(&a.1).then_with(|| a.0.cmp(b.0)));
        details::section(ui, tr("OUTSIDE"), list.len());
        for (k, (what, count)) in list.iter().take(5).enumerate() {
            let count = if words.language.standalone() { words.count(*count) } else { trn!(*count, "{n} file", "{n} files") };
            details::row(ui, widgets, &format!("map-package-outside-{k}"), Icon::External, MUTED(), &label(what), &count, false, "");
        }
        details::more(ui, list.len().min(5), list.len());
    }
    if !unlinked.is_empty() {
        details::section(ui, tr("NOT LINKED"), unlinked.len());
        // Rust's files sit in src; the other languages' anywhere in the package.
        let src = match (units.language, folder.is_empty()) {
            (ModuleLanguage::Rust, true) => b"src/".to_vec(),
            (ModuleLanguage::Rust, false) => [folder.as_slice(), b"/src/"].concat(),
            (_, true) => Vec::new(),
            (_, false) => [folder.as_slice(), b"/"].concat(),
        };
        for (k, (path, reason)) in unlinked.iter().take(100).enumerate() {
            let why = match reason {
                UnlinkedReason::Program => tr("its own program"),
                UnlinkedReason::NotDeclared => tr("not declared"),
                UnlinkedReason::TooLarge => tr("over 1 MiB"),
                UnlinkedReason::NotUtf8 => tr("not UTF-8"),
                UnlinkedReason::Binary => tr("Binary file"),
                UnlinkedReason::Limit => tr("over the read limits"),
                UnlinkedReason::BuildIgnore => tr("build ignore"),
            };
            let shown = path.strip_prefix(src.as_slice()).unwrap_or(path);
            let hover = format!("{}\n{}", label(path), tr("Commits that changed this file"));
            if details::row(ui, widgets, &format!("map-path-{k}"), Icon::File, MUTED(), &label(shown), why, false, &hover) {
                emit(intents, MapIntent::Path(path.clone(), String::new()));
            }
        }
        details::more(ui, unlinked.len().min(100), unlinked.len());
    }
}
