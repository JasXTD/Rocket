use super::{CodeEnd, MAP_LINKS, ModuleLanguage};
use crate::{CancellationToken, FileSearchSource, HistoricalFileKind, ObjectId, Repository, Result, SearchFileContent};
use std::{
    cell::OnceCell,
    collections::{BTreeMap, BTreeSet},
    ops::Range,
    sync::Arc,
};

/// A reference from a file to a file or package in a Git snapshot. Lines start at one.
#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
pub struct AssetReference {
    pub source: Arc<[u8]>,
    pub line: u32,
    pub target: Arc<[u8]>,
    pub kind: &'static str,
    /// Half-open UTF-8 byte columns in the decoded committed source line.
    pub columns: (u32, u32),
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub(super) struct SourceLocation {
    pub line: u32,
    pub columns: (u32, u32),
}

/// A dotted expression can continue beyond the declaration the graph resolves.
/// Keep each identifier's written span until that declaration is known.
#[derive(Clone, Debug)]
pub(super) struct QualifiedName {
    pub parts: Vec<String>,
    sites: Vec<SourceLocation>,
    written_parts: usize,
}

impl QualifiedName {
    pub fn new(mut parts: Vec<String>, sites: impl Iterator<Item = SourceLocation>) -> Self {
        let written_parts = parts.len();
        parts.truncate(32);
        let sites = sites.take(parts.len()).collect();
        Self { parts, sites, written_parts }
    }

    pub fn ends_at(&self, part: usize) -> bool { part + 1 == self.written_parts }

    pub fn site(&self, declaration: usize) -> SourceLocation {
        let mut site = self.sites[declaration];
        if self.sites[0].line == site.line { site.columns.0 = self.sites[0].columns.0; }
        site
    }
}

/// Translate monotonically increasing character positions from a lexer to original UTF-8 bytes.
pub(super) fn byte_offsets(chars: &[char]) -> impl FnMut(usize) -> usize + '_ {
    let (mut cursor, mut byte) = (0, 0);
    move |next| {
        byte += chars[cursor..next].iter().map(|ch| ch.len_utf8()).sum::<usize>();
        cursor = next;
        byte
    }
}

/// Locate original token spans in one decoded source. Most files have no resolved references.
pub(super) struct SourceLines<'a> {
    source: &'a str,
    newlines: OnceCell<Vec<usize>>,
}

impl<'a> SourceLines<'a> {
    pub(super) fn new(source: &'a str) -> Self {
        Self { source, newlines: OnceCell::new() }
    }

    /// Locate a token borrowed from this source, including repeated identical spellings.
    pub(super) fn token(&self, token: &str) -> SourceLocation {
        let start = offset(self.source, token);
        self.location(start..start + token.len())
    }

    pub(super) fn location(&self, span: Range<usize>) -> SourceLocation {
        let breaks = self.newlines.get_or_init(|| self.source.match_indices('\n').map(|(i, _)| i).collect());
        let row = breaks.partition_point(|&i| i < span.start);
        let start = row.checked_sub(1).map_or(0, |i| breaks[i] + 1);
        let end = breaks.get(row).copied().unwrap_or(self.source.len()).min(span.end);
        // A token folded across physical lines highlights only the text on its first line.
        let end = end - usize::from(self.source.as_bytes().get(end) == Some(&b'\n') && self.source[span.start..end].ends_with('\r'));
        SourceLocation { line: row as u32 + 1, columns: ((span.start - start) as u32, (end - start) as u32) }
    }
}

/// Byte position of a slice borrowed from this parser input.
pub(super) fn offset(input: &str, slice: &str) -> usize {
    slice.as_ptr() as usize - input.as_ptr() as usize
}

impl Repository {
    /// Open the pinned source in the same encoding used to index its reference columns.
    pub fn map_reference_file(&self, commit: &ObjectId, site: &AssetReference, cancel: &CancellationToken) -> Result<SearchFileContent> {
        let mut content = self.search_file(&FileSearchSource::Commit(commit.clone()), &site.source, site.line.into(), cancel)?;
        // The map's source size limit fits the whole-blob preview, including UTF-16 sources.
        if let SearchFileContent::Whole(file) = &mut content
            && file.kind == HistoricalFileKind::Binary
            && let Some(text) = super::source_utf16(&site.source, &file.bytes)
        {
            file.bytes = text.into_bytes();
            file.kind = HistoricalFileKind::Text;
        }
        Ok(content)
    }
}

/// Both ends open the same source location. Reuse paths for repeated references.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct AssetReferences {
    files: SitesByPath,
    /// Repository-root packages have file cards in Folders, but no directory card.
    root_cards: BTreeMap<Vec<u8>, BTreeSet<RootPackage>>,
    root_sites: BTreeMap<RootPackage, BTreeSet<AssetReference>>,
    /// A declared package can span directories. Its graph endpoints can differ
    /// from both the file containing the usage and the file declaring its target.
    package_links: BTreeMap<Arc<[u8]>, SitesByPath>,
    count: usize,
    pub limited: bool,
}

type SitesByPath = BTreeMap<Arc<[u8]>, BTreeSet<AssetReference>>;

#[derive(Clone, Debug, PartialEq, Eq, PartialOrd, Ord)]
enum RootPackage { Go, Named(ModuleLanguage, String) }

/// Sorted distinct locations for a selected card. A root C# file can represent
/// several namespaces, so merge their incoming sites lazily when it is selected.
pub struct ReferenceSites<'a>(SiteSets<'a>);

enum SiteSets<'a> {
    Pair(std::collections::btree_set::Union<'a, AssetReference>),
    Several(Vec<std::iter::Peekable<std::collections::btree_set::Iter<'a, AssetReference>>>),
}

impl<'a> ReferenceSites<'a> {
    /// Iterate two sets in source order, showing a location only once.
    pub fn pair(a: Option<&'a BTreeSet<AssetReference>>, b: Option<&'a BTreeSet<AssetReference>>) -> Option<Self> {
        static EMPTY: BTreeSet<AssetReference> = BTreeSet::new();
        let (a, b) = (a.unwrap_or(&EMPTY), b.unwrap_or(&EMPTY));
        (!a.is_empty() || !b.is_empty()).then(|| Self(SiteSets::Pair(a.union(b))))
    }
}

impl<'a> Iterator for ReferenceSites<'a> {
    type Item = &'a AssetReference;
    fn next(&mut self) -> Option<Self::Item> {
        match &mut self.0 {
            SiteSets::Pair(sites) => sites.next(),
            SiteSets::Several(sets) => {
                let next = sets.iter_mut().filter_map(|s| s.peek().copied()).min()?;
                for set in sets { if set.peek().copied() == Some(next) { set.next(); } }
                Some(next)
            }
        }
    }
}

impl AssetReferences {
    pub fn for_file(&self, path: &[u8]) -> Option<&BTreeSet<AssetReference>> {
        self.files.get(path)
    }

    fn root_sets(&self, path: &[u8]) -> impl Iterator<Item = &BTreeSet<AssetReference>> {
        self.root_cards.get(path).into_iter().flatten().filter_map(|group| self.root_sites.get(group))
    }

    /// Locations that produced this directed Folders link before its endpoints
    /// were projected onto visible cards.
    pub fn visit_link_sites(&self, from: &CodeEnd, to: &CodeEnd, mut visit: impl FnMut(&AssetReference)) {
        let (src, dst) = (from.path.as_slice(), to.path.as_slice());
        if !from.folder && let (Some(a), Some(b)) = (self.for_file(src), self.for_file(dst)) {
            for site in a.intersection(b) {
                if site.source.as_ref() == src && site.target.as_ref() == dst { visit(site); }
            }
        }
        if self.package_links.is_empty() { return; }
        let group = |end: &CodeEnd| end.folder || self.root_cards.contains_key(&end.path);
        if group(from) && group(to) {
            let source = if from.folder { src } else { b"" };
            let target = if to.folder { dst } else { b"" };
            let Some(sites) = self.package_links.get(source).and_then(|targets| targets.get(target)) else { return };
            let on_card = |end: &CodeEnd, site: &AssetReference| {
                end.folder || self.for_file(&end.path).is_some_and(|s| s.contains(site))
                    || self.root_sets(&end.path).any(|s| s.contains(site))
            };
            for site in sites {
                if (site.source.as_ref() != src || site.target.as_ref() != dst) && on_card(from, site) && on_card(to, site) {
                    visit(site);
                }
            }
        }
    }

    fn path(&self, p: &[u8]) -> Arc<[u8]> {
        self.files.get_key_value(p).map_or_else(|| Arc::from(p), |(key, _)| key.clone())
    }

    pub(super) fn package_link(&mut self, from: &[u8], to: &[u8], site: &AssetReference) {
        let (from, to) = (self.path(from), self.path(to));
        self.package_links.entry(from).or_default().entry(to).or_default().insert(site.clone());
    }

    /// Include package imports for the file cards standing in for a root directory.
    pub fn for_node(&self, path: &[u8]) -> Option<ReferenceSites<'_>> {
        let direct = self.files.get(path);
        if path.is_empty() { return ReferenceSites::pair(direct, self.root_sites.get(&RootPackage::Go)); }
        let mut roots = self.root_sets(path).filter(|s| !s.is_empty());
        let first = roots.next();
        let Some(second) = roots.next() else { return ReferenceSites::pair(direct, first) };
        let sets = direct.into_iter().chain(first).chain(Some(second)).chain(roots).map(|s| s.iter().peekable()).collect();
        Some(ReferenceSites(SiteSets::Several(sets)))
    }

    pub(super) fn root_go_file(&mut self, file: &[u8]) {
        self.root_cards.entry(file.to_vec()).or_default().insert(RootPackage::Go);
    }

    pub(super) fn root_named_file(&mut self, file: &[u8], language: ModuleLanguage, package: &str) {
        self.root_cards.entry(file.to_vec()).or_default().insert(RootPackage::Named(language, package.to_owned()));
    }

    pub(super) fn root_named_import(&mut self, language: ModuleLanguage, package: &str, site: &AssetReference) {
        self.root_sites.entry(RootPackage::Named(language, package.to_owned())).or_default().insert(site.clone());
    }

    pub(super) fn root_named_files(&self, language: ModuleLanguage, package: &str) -> impl Iterator<Item = &[u8]> {
        let group = RootPackage::Named(language, package.to_owned());
        self.root_cards.iter().filter(move |(_, groups)| groups.contains(&group)).map(|(file, _)| file.as_slice())
    }

    pub(super) fn add(&mut self, source: &[u8], target: &[u8], location: SourceLocation, kind: &'static str) {
        self.insert(source, target, location, kind);
    }

    /// Go connects package directories, but opening a reference always reads the importing file.
    pub(super) fn go_import(&mut self, source: &[u8], target: &[u8], location: SourceLocation) {
        let dest = if target.is_empty() { b"." } else { target };
        if let Some(site) = self.insert(source, dest, location, "import") {
            self.group(super::packages::parent(source), &site);
            self.package_link(super::packages::parent(source), target, &site);
            if target.is_empty() { self.root_sites.entry(RootPackage::Go).or_default().insert(site); }
        }
    }

    pub(super) fn insert(&mut self, source: &[u8], target: &[u8], location: SourceLocation, kind: &'static str) -> Option<AssetReference> {
        let site = AssetReference {
            source: self.path(source),
            target: self.path(target),
            line: location.line,
            columns: location.columns,
            kind,
        };
        self.record(&site).then_some(site)
    }

    fn record(&mut self, site: &AssetReference) -> bool {
        if self.count == MAP_LINKS {
            let present = self.files.get(&site.source).is_some_and(|sites| sites.contains(site));
            self.limited |= !present;
            return present;
        }
        if self.files.entry(site.source.clone()).or_default().insert(site.clone()) {
            self.files.entry(site.target.clone()).or_default().insert(site.clone());
            self.count += 1;
        }
        true
    }

    /// A directory card may represent the caller or the imported package.
    pub(super) fn group(&mut self, path: &[u8], site: &AssetReference) {
        if path == site.source.as_ref() || path == site.target.as_ref() { return; }
        if let Some(sites) = self.files.get_mut(path) {
            sites.insert(site.clone());
        } else {
            self.files.insert(Arc::from(path), BTreeSet::from([site.clone()]));
        }
    }

    pub(super) fn merge(&mut self, other: Self) {
        for (file, mut groups) in other.root_cards {
            self.root_cards.entry(file).or_default().append(&mut groups);
        }
        self.limited |= other.limited;
        if self.count == 0 {
            self.files = other.files;
            self.root_sites = other.root_sites;
            self.package_links = other.package_links;
            self.count = other.count;
            return;
        }
        for (path, sites) in &other.files {
            for site in sites.iter().filter(|s| &s.source == path) {
                self.record(site);
            }
        }
        // Replay directory memberships only for sites retained under the combined limit.
        for (path, sites) in other.files {
            for site in sites {
                if path != site.source && path != site.target && self.files.get(&site.source).is_some_and(|set| set.contains(&site)) {
                    self.group(&path, &site);
                }
            }
        }
        for (package, sites) in other.root_sites {
            let accepted = sites.into_iter().filter(|site| self.files.get(&site.source).is_some_and(|set| set.contains(site)));
            self.root_sites.entry(package).or_default().extend(accepted);
        }
        for (from, targets) in other.package_links {
            for (to, sites) in targets {
                let mut accepted = sites.into_iter().filter(|s| self.files.get(&s.source).is_some_and(|set| set.contains(s))).peekable();
                if accepted.peek().is_some() {
                    self.package_links.entry(from.clone()).or_default().entry(to).or_default().extend(accepted);
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn end(path: &[u8], folder: bool) -> CodeEnd { CodeEnd { path: path.to_vec(), folder, go_package: false } }

    #[test]
    fn later_folder_reads_keep_go_package_locations_once() {
        let mut index = AssetReferences::default();
        let location = SourceLocation { line: 2, columns: (8, 17) };
        index.add(b"index.html", b"theme.css", location, "stylesheet");
        let mut next = AssetReferences::default();
        next.go_import(b"cmd/main.go", b"", location);
        next.go_import(b"lib.go", b"store", location);
        next.root_go_file(b"lib.go");
        index.root_go_file(b"other.go");
        index.merge(next.clone());
        index.merge(next);
        assert_eq!(index.count, 3);
        assert_eq!(index.for_file(b"cmd"), index.for_file(b"cmd/main.go"));
        assert_eq!(index.for_node(b"lib.go").unwrap().count(), 2);
        assert_eq!(index.for_node(b"other.go").unwrap().count(), 1);
        let rows = |from, to| {
            let mut sources = Vec::new();
            index.visit_link_sites(&from, &to, |s| sources.push(s.source.clone()));
            sources
        };
        assert_eq!(rows(end(b"cmd", true), end(b"other.go", false)), [Arc::<[u8]>::from(b"cmd/main.go".as_slice())]);
        assert!(rows(end(b"other.go", false), end(b"store", true)).is_empty());
    }

    #[test]
    fn folder_projection_uses_the_directed_edge_even_when_a_package_spans_directories() {
        let mut part = AssetReferences::default();
        let site = part.insert(b"client/Main.java", b"sdk/Panel.java", SourceLocation { line: 9, columns: (4, 18) }, "qualified name").unwrap();
        for dir in [b"client".as_slice(), b"app", b"sdk"] { part.group(dir, &site); }
        part.package_link(b"app", b"sdk", &site);
        let mut index = AssetReferences::default();
        index.add(b"index.html", b"style.css", SourceLocation { line: 1, columns: (0, 4) }, "stylesheet");
        index.merge(part.clone());
        index.merge(part);
        let count = |from, to| {
            let mut n = 0;
            index.visit_link_sites(&from, &to, |_| n += 1);
            n
        };
        assert_eq!(count(end(b"app", true), end(b"sdk", true)), 1);
        assert_eq!(count(end(b"client/Main.java", false), end(b"sdk/Panel.java", false)), 1);
        assert_eq!(count(end(b"client", true), end(b"app", true)), 0, "both directories stand for the caller");
        assert_eq!(count(end(b"sdk", true), end(b"app", true)), 0);
        assert_eq!(count(end(b"style.css", false), end(b"index.html", false)), 0);
    }

    #[test]
    fn rereading_at_capacity_keeps_distinct_lines_and_flags_only_new_sites() {
        let mut index = AssetReferences::default();
        let site = |line| SourceLocation { line, columns: (0, 1) };
        for line in 1..=MAP_LINKS as u32 {
            index.add(b"caller", b"asset", site(line), "url()");
        }
        index.add(b"caller", b"asset", site(2), "url()");
        assert!(!index.limited);
        index.add(b"caller", b"another", site(2), "url()");
        assert!(index.limited);
        assert_eq!(index.for_file(b"asset").unwrap().len(), MAP_LINKS);
        assert_eq!(index.for_file(b"caller"), index.for_file(b"asset"));
        assert!(index.for_file(b"another").is_none());
    }
}
