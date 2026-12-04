//! Deliberately conservative manifest reader. Recognizes literal local path
//! dependencies without executing Cargo or treating comments/strings as code.
use super::*;
use super::references::{SourceLines, SourceLocation};
use std::sync::Arc;

pub(super) fn connect(
    map: &mut RepositoryMap,
    index: &BTreeMap<Vec<u8>, usize>,
    manifests: &[(Vec<u8>, ObjectId, usize)],
    blobs: &[&[u8]],
    cancel: &CancellationToken,
) -> Result<()> {
    let mut packages = BTreeMap::new();
    let mut catalog = BTreeMap::new();
    for ((path, _, _), blob) in manifests.iter().zip(blobs) {
        cancel.check()?;
        let Ok(text) = std::str::from_utf8(blob) else {
            map.notes
                .push("A non-UTF-8 Cargo manifest was skipped.".into());
            continue;
        };
        let folder = packages::parent(path);
        let manifest = manifest(text, folder);
        if let Some(name) = &manifest.name
            && let Some(&at) = index.get(if folder.is_empty() {
                path.as_slice()
            } else {
                folder
            })
        {
            map.nodes[at].kind = MapNodeKind::Crate;
            map.nodes[at].label = name.as_bytes().to_vec();
            map.nodes[at].detail = "Cargo package · committed manifest".as_bytes().to_vec();
            packages.insert(folder.to_vec(), at);
        }
        catalog.insert(folder.to_vec(), manifest);
    }
    let mut remaining_sites = MAP_LINKS;
    for (folder, &from) in &packages {
        let manifest = &catalog[folder];
        let workspace = manifest.workspace(folder, &catalog, |dir| {
            index.contains_key(&packages::join(dir, b"Cargo.toml"))
        });
        let mut destinations = BTreeSet::new();
        for (_, name, dep) in manifest.declarations() {
            cancel.check()?;
            let Some(path) = dep.declaration(name, workspace).and_then(|d| d.path.as_ref()) else { continue };
            let Some(&to) = packages.get(&path.folder) else { continue };
            if from == to { continue; }
            if destinations.insert(to) {
                map.links.push(link(from, to, MapLinkKind::DependsOn));
            }
            let target = &catalog[&path.folder];
            let (definition, member) = if let (Some(member), Some(workspace)) = (dep.inherited, workspace) {
                (workspace.reference(target, path.site, "workspace dependency"),
                 Some(manifest.reference(target, member, "inherited dependency")))
            } else {
                (manifest.reference(target, path.site, "path dependency"), None)
            };
            record_sites(map, from, to, definition, member, &mut remaining_sites);
        }
    }
    Ok(())
}

fn record_sites(
    map: &mut RepositoryMap, from: usize, to: usize, definition: AssetReference,
    member: Option<AssetReference>, remaining: &mut usize,
) {
    let sites = [Some(definition), member];
    let incoming = map.package_sites.entry(to).or_default();
    // A shared workspace line consumes one slot across all its members. Keep an
    // inherited entry and its definition together even when the map reaches its limit.
    if *remaining < 2 && sites.iter().flatten().filter(|s| !incoming.contains(*s)).count() > *remaining {
        map.limited = true;
        return;
    }
    for site in sites.iter().flatten() {
        *remaining -= usize::from(incoming.insert(site.clone()));
    }
    map.package_sites.entry(from).or_default().extend(sites.into_iter().flatten());
}

fn literal(value: &str) -> Option<&str> {
    let value = value.trim();
    let quote = value.as_bytes().first().copied()?;
    if !b"'\"".contains(&quote) || value.len() < 2 || value.as_bytes().last() != Some(&quote) {
        return None;
    }
    let body = &value[1..value.len() - 1];
    if body.contains(['\n', '\r'])
        || (quote == b'"' && body.contains('\\'))
        || body.as_bytes().contains(&quote)
    {
        return None;
    }
    Some(body)
}
fn outside(text: &str, delimiter: u8) -> Vec<&str> {
    let mut quote = 0;
    let mut escape = false;
    let mut start = 0;
    let mut parts = Vec::new();
    for (i, c) in text.bytes().enumerate() {
        if quote != 0 {
            if escape {
                escape = false;
            } else if c == b'\\' && quote == b'"' {
                escape = true;
            } else if c == quote {
                quote = 0;
            }
        } else if b"'\"".contains(&c) {
            quote = c;
        } else if c == delimiter {
            parts.push(&text[start..i]);
            start = i + 1;
        }
    }
    parts.push(&text[start..]);
    parts
}
fn assignment(line: &str) -> Option<(&str, &str)> {
    let (a, b) = line.split_once('=')?;
    Some((a.trim(), b.trim()))
}
#[derive(Default)]
struct Dependency {
    path: Option<LocalPath>,
    package: Option<String>,
    inherited: Option<SourceLocation>,
}

struct LocalPath {
    /// Resolved relative to the manifest containing the literal.
    folder: Vec<u8>,
    site: SourceLocation,
}

impl Dependency {
    fn field(&mut self, field: &str, value: &str, folder: &[u8], lines: &SourceLines<'_>) {
        let Some(field) = key_name(field) else { return };
        match field {
            "path" => self.path = literal(value).and_then(|p| Some(LocalPath {
                folder: relative(folder, p.as_bytes())?, site: lines.token(p),
            })),
            "package" => self.package = Some(literal(value).unwrap_or_default().to_owned()),
            "workspace" => self.inherited = (value == "true").then(|| lines.token(field)),
            _ => {}
        }
    }

    fn declaration<'a>(&'a self, key: &str, workspace: Option<&'a Manifest>) -> Option<&'a Self> {
        if self.inherited.is_some() {
            workspace?.shared.get(key)
        } else {
            Some(self)
        }
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
enum Scope {
    Code,
    Build,
    Workspace,
}

struct DependencyTable {
    scope: Scope,
    entries: BTreeMap<String, Dependency>,
}

#[derive(Default)]
pub(super) struct Manifest {
    file: Arc<[u8]>,
    pub name: Option<String>,
    pub build: Option<String>,
    library_name: Option<String>,
    is_workspace: bool,
    workspace: Option<String>,
    members: BTreeSet<Vec<u8>>,
    excludes: Option<BTreeSet<Vec<u8>>>,
    shared: BTreeMap<String, Dependency>,
    dependencies: Vec<DependencyTable>,
}

fn workspace_paths(
    value: &str,
    lines: &mut std::str::Lines<'_>,
    folder: &[u8],
) -> Option<BTreeSet<Vec<u8>>> {
    let mut line = value.strip_prefix('[')?.trim();
    let mut rest = lines.clone();
    let mut list = String::new();
    loop {
        // Leave unsupported strings to the manifest's multiline scanner.
        if line.contains("'''") || line.contains("\"\"\"") {
            return None;
        }
        if !line.is_empty() && !line.starts_with(['\'', '"', ',', ']']) {
            return None;
        }
        if let Some(end) = line.strip_suffix(']') {
            list.push_str(end);
            break;
        }
        list.push_str(line);
        list.push('\n');
        let Some(next) = rest.next() else {
            *lines = rest;
            return None;
        };
        line = outside(next, b'#')[0].trim();
    }
    let paths = outside(&list, b',')
        .into_iter()
        .filter(|entry| !entry.trim().is_empty())
        .map(|entry| relative(folder, literal(entry)?.as_bytes()))
        .collect::<Option<_>>()?;
    *lines = rest;
    Some(paths)
}

fn key_name(key: &str) -> Option<&str> {
    let key = key.trim();
    if !key.is_empty()
        && key
            .bytes()
            .all(|b| b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_'))
    {
        Some(key)
    } else {
        literal(key)
    }
}

fn dependency_table(header: &str) -> Option<(Scope, Option<&str>)> {
    let parts = outside(header, b'.');
    let (scope, tail) = match parts.as_slice() {
        ["workspace", "dependencies", tail @ ..] => (Scope::Workspace, tail),
        ["target", _, group, tail @ ..] | [group, tail @ ..] => (
            match group.trim() {
                "dependencies" | "dev-dependencies" => Scope::Code,
                "build-dependencies" => Scope::Build,
                _ => return None,
            },
            tail,
        ),
        _ => return None,
    };
    match tail {
        [] => Some((scope, None)),
        [name] => Some((scope, Some(*name))),
        _ => None,
    }
}

pub(super) fn manifest(text: &str, folder: &[u8]) -> Manifest {
    let mut parsed = Manifest {
        file: packages::join(folder, b"Cargo.toml").into(),
        build: Some("build.rs".into()),
        excludes: Some(BTreeSet::new()),
        ..Manifest::default()
    };
    let mut section = "";
    let mut table = None;
    // Unrecognized/multiline declarations stay unlinked instead of guessed.
    let mut multiline = None;
    let locations = SourceLines::new(text);
    let mut lines = text.strip_prefix('\u{feff}').unwrap_or(text).lines();
    while let Some(raw) = lines.next() {
        if let Some(delimiter) = multiline {
            if raw.contains(delimiter) {
                multiline = None;
            }
            continue;
        }
        let line = outside(raw, b'#')[0].trim();
        if assignment(line).is_some_and(|(key, _)| {
            matches!(
                (section, key),
                ("workspace", "exclude") | ("", "workspace.exclude")
            )
        }) && (line.contains("'''") || line.contains("\"\"\""))
        {
            parsed.excludes = None;
        }
        if matches!(section, "package" | "project")
            && assignment(line).is_some_and(|(k, v)| {
                k == "build" && (v.starts_with("\"\"\"") || v.starts_with("'''"))
            })
        {
            parsed.build = None;
        }
        if line.contains("\"\"\"") {
            if line.matches("\"\"\"").count() % 2 == 1 {
                multiline = Some("\"\"\"");
            }
            continue;
        }
        if line.contains("'''") {
            if line.matches("'''").count() % 2 == 1 {
                multiline = Some("'''");
            }
            continue;
        }
        if line.starts_with('[') {
            section = line
                .strip_prefix('[')
                .and_then(|s| s.strip_suffix(']'))
                .unwrap_or_default()
                .trim();
            parsed.is_workspace |= section == "workspace" || section.starts_with("workspace.");
            table = dependency_table(section);
            if let Some((scope, _)) = table
                && scope != Scope::Workspace
            {
                parsed.dependencies.push(DependencyTable {
                    scope,
                    entries: BTreeMap::new(),
                });
            }
            continue;
        }
        let Some((key, value)) = assignment(line) else {
            continue;
        };
        match (section, key) {
            ("package", "name") => parsed.name = literal(value).map(str::to_owned),
            ("package", "workspace") => parsed.workspace = Some(literal(value).unwrap_or_default().to_owned()),
            ("lib", "name") => parsed.library_name = Some(literal(value).unwrap_or_default().to_owned()),
            ("workspace", "exclude") | ("", "workspace.exclude") => {
                parsed.excludes = workspace_paths(value, &mut lines, folder)
            }
            ("workspace", "members") | ("", "workspace.members") => {
                parsed.members = workspace_paths(value, &mut lines, folder).unwrap_or_default()
            }
            ("package" | "project", "build") => {
                parsed.build = if value == "true" {
                    Some("build.rs".into())
                } else {
                    literal(value).map(str::to_owned)
                }
            }
            _ => {}
        }
        let Some((scope, entry)) = table else {
            continue;
        };
        let keys = outside(key, b'.');
        let (name, field) = match (entry, keys.as_slice()) {
            (Some(name), [field]) => (name, Some(*field)),
            (None, [name]) => (*name, None),
            (None, [name, field]) => (*name, Some(*field)),
            _ => continue,
        };
        let Some(name) = key_name(name) else { continue };
        let entries = if scope == Scope::Workspace {
            &mut parsed.shared
        } else {
            &mut parsed.dependencies.last_mut().unwrap().entries
        };
        let dep = entries.entry(name.to_owned()).or_default();
        if let Some(field) = field {
            dep.field(field, value, folder, &locations);
        } else if let Some(inner) = value.strip_prefix('{').and_then(|v| v.strip_suffix('}')) {
            for field in outside(inner, b',') {
                if let Some((key, value)) = assignment(field) {
                    dep.field(key, value, folder, &locations);
                }
            }
        }
    }
    parsed
}

/// A name with no single local target stays unresolved across target-specific tables.
#[derive(Default)]
pub(super) struct Imports<'a> {
    own: String,
    code: HashMap<String, Option<&'a [u8]>>,
    build: HashMap<String, Option<&'a [u8]>>,
}

impl Imports<'_> {
    /// The package folder shown by the map, or a file for a root package or a program's own library.
    pub(super) fn target<'a>(
        &'a self, name: &str, build: bool, own_library: Option<&'a [u8]>, known: impl Fn(&[u8]) -> bool,
    ) -> Option<(&'a [u8], bool)> {
        let dependencies = if build { &self.build } else { &self.code };
        match dependencies.get(name) {
            Some(Some(folder)) if !folder.is_empty() => Some((*folder, true)),
            Some(Some(_)) => [b"src/lib.rs".as_slice(), b"src/main.rs"].into_iter().find(|p| known(p)).map(|p| (p, false)),
            None if !build && name == self.own => own_library.map(|p| (p, false)),
            _ => None,
        }
    }
}

impl Manifest {
    fn reference(&self, target: &Self, site: SourceLocation, kind: &'static str) -> AssetReference {
        AssetReference {
            source: self.file.clone(), target: target.file.clone(), kind,
            line: site.line, columns: site.columns,
        }
    }

    fn declarations(&self) -> impl Iterator<Item = (Scope, &str, &Dependency)> {
        self.dependencies.iter().flat_map(|table| {
            table
                .entries
                .iter()
                .map(|(key, dep)| (table.scope, key.as_str(), dep))
        })
    }

    fn workspace<'a>(
        &self,
        member: &[u8],
        manifests: &'a BTreeMap<Vec<u8>, Self>,
        has_manifest: impl Fn(&[u8]) -> bool,
    ) -> Option<&'a Self> {
        if !self.declarations().any(|(_, _, dep)| dep.inherited.is_some()) {
            return None;
        }
        let (root, manifest) = if let Some(path) = &self.workspace {
            manifests
                .get_key_value(&relative(member, path.as_bytes())?)
                .filter(|(_, m)| m.is_workspace)?
        } else {
            let mut folder = member;
            loop {
                match manifests.get_key_value(folder) {
                    Some(entry) if entry.1.is_workspace => break entry,
                    // A skipped manifest might be a nearer workspace. Don't inherit past it.
                    None if has_manifest(folder) => return None,
                    _ => {}
                }
                if folder.is_empty() {
                    return None;
                }
                folder = packages::parent(folder);
            }
        };
        // An explicitly listed member can live inside an excluded directory.
        if root.as_slice() == member || manifest.members.contains(member) {
            return Some(manifest);
        }
        let excludes = manifest.excludes.as_ref()?;
        if !excludes.is_empty() {
            let mut folder = member;
            loop {
                if excludes.contains(folder) {
                    return None;
                }
                if folder.is_empty() {
                    break;
                }
                folder = packages::parent(folder);
            }
        }
        Some(manifest)
    }

    pub(super) fn imports<'a>(
        &self,
        folder: &[u8],
        manifests: &'a BTreeMap<Vec<u8>, Self>,
        has_manifest: impl Fn(&[u8]) -> bool,
    ) -> Imports<'a> {
        let own = self
            .library_name
            .clone()
            .unwrap_or_else(|| self.name.as_deref().unwrap_or_default().replace('-', "_"));
        let mut imports = Imports {
            own,
            ..Imports::default()
        };
        let workspace = self.workspace(folder, manifests, has_manifest);
        for (scope, name, dep) in self.declarations() {
            let mut alias = name.replace('-', "_");
            let target = dep.declaration(name, workspace).and_then(|declaration| {
                let (target, manifest) = manifests.get_key_value(&declaration.path.as_ref()?.folder)?;
                if manifest.name.as_deref()? != declaration.package.as_deref().unwrap_or(name) {
                    return None;
                }
                if declaration.package.is_none()
                    && let Some(lib) = &manifest.library_name
                {
                    alias.clone_from(lib);
                }
                Some(target.as_slice())
            });
            let targets = if scope == Scope::Build {
                &mut imports.build
            } else {
                &mut imports.code
            };
            let previous = targets.entry(alias).or_insert(target);
            if *previous != target {
                *previous = None;
            }
        }
        imports
    }
}

pub(super) fn relative(base: &[u8], path: &[u8]) -> Option<Vec<u8>> {
    if path.is_empty()
        || path.starts_with(b"/")
        || path.contains(&b'\\')
        || path.contains(&b':')
        || path.contains(&0)
    {
        return None;
    }
    let mut parts = base
        .split(|b| *b == b'/')
        .filter(|p| !p.is_empty())
        .map(<[u8]>::to_vec)
        .collect::<Vec<_>>();
    for part in path.split(|b| *b == b'/') {
        match part {
            b"" | b"." => {}
            b".." => {
                parts.pop()?;
            }
            p => parts.push(p.to_vec()),
        }
    }
    Some(parts.join(&b'/'))
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn inherited_package_sites_share_the_definition_and_fit_as_a_pair() {
        let target = manifest("", b"lib");
        let site = |folder: &[u8], kind| manifest("", folder).reference(&target, SourceLocation { line: 3, columns: (2, 6) }, kind);
        let definition = site(b"", "workspace dependency");
        let member = |folder: &[u8]| Some(site(folder, "inherited dependency"));
        let mut map = RepositoryMap::default();
        let mut remaining = 3;
        record_sites(&mut map, 1, 0, definition.clone(), member(b"one"), &mut remaining);
        assert_eq!(remaining, 1);
        record_sites(&mut map, 2, 0, site(b"other", "workspace dependency"), member(b"two"), &mut remaining);
        assert!(map.limited);
        assert_eq!(remaining, 1);
        assert!(map.package_reference_sites(2).is_none());
        record_sites(&mut map, 3, 0, definition.clone(), member(b"three"), &mut remaining);
        assert_eq!(remaining, 0);
        assert_eq!(map.package_sites[&0].len(), 3);
        for package in [1, 3] {
            assert_eq!(map.package_sites[&package].len(), 2);
            assert!(map.package_sites[&package].contains(&definition));
        }
    }

    #[test]
    fn manifest_literals_ignore_comments_strings_and_unsupported_syntax() {
        let parsed = manifest(
            "[package]\nname = '検索'\n[dependencies]\na={path='../core',version='1'} # path='fake'\nb='path=\"../wrong\"'\n# c={path='../wrong'}\n[dependencies.helper]\npath='../helper'\n[package.metadata]\ntext='''\n[dependencies]\nx={path='../wrong'}\n# still string content'''\n[build-dependencies]\ncodegen.path='../build'\n",
            b"crates/ui",
        );
        assert_eq!(parsed.name.as_deref(), Some("検索"));
        let paths: Vec<_> = parsed
            .declarations()
            .filter_map(|(_, _, dep)| dep.path.as_ref().map(|p| p.folder.as_slice()))
            .collect();
        assert_eq!(paths, [b"crates/core".as_slice(), b"crates/helper", b"crates/build"]);
        assert_eq!(
            relative(b"crates/ui", b"../core"),
            Some(b"crates/core".to_vec())
        );
        assert_eq!(relative(b"crates/ui", b"../../../outside"), None);
    }

    #[test]
    fn inheritance_uses_the_selected_workspace_and_stops_at_an_unread_manifest() {
        let catalog: BTreeMap<_, _> = [
            ("", "[workspace.dependencies]\nshared={path='outer-lib'}"),
            ("outer-lib", "[package]\nname='shared'"),
            (
                "inner",
                "[workspace.dependencies]\nshared={path='inner-lib'}",
            ),
            ("inner/inner-lib", "[package]\nname='shared'"),
        ]
        .into_iter()
        .map(|(p, text)| (p.as_bytes().to_vec(), manifest(text, p.as_bytes())))
        .collect();
        let inherited = "[dependencies]\nshared={workspace=true}";
        let folder = b"inner/crates/app";
        let member = manifest(inherited, folder);
        assert_eq!(
            member.imports(folder, &catalog, |_| false).code["shared"],
            Some(b"inner/inner-lib".as_slice())
        );
        let explicit = manifest(
            &format!("[package]\nworkspace='../../..'\n{inherited}"),
            folder,
        );
        assert_eq!(
            explicit.imports(folder, &catalog, |_| false).code["shared"],
            Some(b"outer-lib".as_slice())
        );
        assert_eq!(
            member
                .imports(folder, &catalog, |dir| dir == b"inner/crates")
                .code["shared"],
            None
        );
    }

    #[test]
    fn conflicting_or_unverified_dependency_paths_stay_unresolved() {
        let catalog: BTreeMap<_, _> = ["first", "second"]
            .into_iter()
            .map(|p| {
                (
                    p.as_bytes().to_vec(),
                    manifest("[package]\nname='shared'", p.as_bytes()),
                )
            })
            .collect();
        let app = manifest(
            "[dependencies]\nshared={path='../first'}\nwrong={path='../first'}\nmissing={path='../missing'}\n[target.'cfg(windows)'.dependencies.shared]\npath='../second'",
            b"app",
        );
        let imports = app.imports(b"app", &catalog, |_| false);
        for name in ["shared", "wrong", "missing"] {
            assert_eq!(imports.code[name], None);
        }
    }
}
