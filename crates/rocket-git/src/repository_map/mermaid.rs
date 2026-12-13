use super::*;
use std::fmt::Write;

/// The left-to-right flowchart used by both the live preview and the text export.
pub struct MermaidGraph {
    nodes: Vec<(usize, String)>,
    edges: Vec<MermaidEdge>,
    partial_view: bool,
}

pub struct MermaidEdge {
    pub from: usize,
    pub to: usize,
    pub label: String,
    pub directed: bool,
}

impl MermaidGraph {
    pub fn nodes(&self) -> &[(usize, String)] {
        &self.nodes
    }
    pub fn edges(&self) -> &[MermaidEdge] {
        &self.edges
    }

    /// The view can hit its own display or source limits even when the tree is complete.
    pub fn mark_partial(&mut self) {
        self.partial_view = true;
    }

    pub fn from_map<'a>(
        map: &RepositoryMap,
        visible: &[usize],
        links: impl IntoIterator<Item = &'a MapLink>,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        let nodes = visible.iter().map(|&i| {
            let n = map.nodes.get(i).ok_or_else(malformed)?;
            Ok((i, Self::node_label(n)))
        });
        Self::from_view(
            map.kind,
            nodes,
            links.into_iter().map(|e| (e.from, e.to, e.kind, e.weight)),
            cancel,
        )
    }

    pub fn node_label(n: &MapNode) -> String {
        let name = n
            .key
            .strip_prefix(b"module:")
            .filter(|p| n.kind == MapNodeKind::Module && !p.is_empty())
            .unwrap_or(&n.label);
        let mut title = String::from_utf8_lossy(name).into_owned();
        if let Some(id) = &n.commit {
            write!(title, " · {}", &id.as_str()[..12]).unwrap();
        }
        title
    }

    /// Visible cards can include a folder's grouped files, which have no repository node.
    pub fn from_view(
        kind: MapKind,
        nodes: impl ExactSizeIterator<Item = Result<(usize, String)>>,
        links: impl Iterator<Item = (usize, usize, MapLinkKind, usize)>,
        cancel: &CancellationToken,
    ) -> Result<Self> {
        cancel.check()?;
        let limit = || {
            Error::InvalidInput("Mermaid requires 1–240 visible nodes and at most 12,000 connections. Narrow the map first.".into())
        };
        if !(1..=240).contains(&nodes.len()) {
            return Err(limit());
        }
        let mut selected = BTreeSet::new();
        let mut graph = Self {
            nodes: Vec::with_capacity(nodes.len()),
            edges: Vec::new(),
            partial_view: false,
        };
        for node in nodes {
            cancel.check()?;
            let (id, mut title) = node?;
            if !selected.insert(id) {
                return Err(malformed());
            }
            if title.contains(char::is_control) {
                title = title.replace(char::is_control, " ");
            }
            graph.nodes.push((id, title));
        }
        for (i, (from, to, relation, weight)) in links.enumerate() {
            cancel.check()?;
            if i >= MAP_LINKS {
                return Err(limit());
            }
            if !selected.contains(&from) || !selected.contains(&to) {
                continue;
            }
            let mut label = match relation {
                MapLinkKind::Contains => "contains",
                MapLinkKind::DependsOn if kind == MapKind::Modules => "uses",
                MapLinkKind::DependsOn => "depends on",
                MapLinkKind::Parent => "parent",
                MapLinkKind::Changes => "changed",
                MapLinkKind::SharedFiles => "shared files",
            }
            .to_owned();
            if weight > 1 {
                write!(label, " ({weight})").unwrap();
            }
            graph.edges.push(MermaidEdge {
                from,
                to,
                label,
                directed: relation != MapLinkKind::SharedFiles,
            });
        }
        Ok(graph)
    }

    /// Labels are data. No URL, callbacks, HTML or Mermaid configuration is emitted.
    pub fn source(&self, map: &RepositoryMap, cancel: &CancellationToken) -> Result<String> {
        let mut out = format!(
            "%% Rocket {:?} map · visible view, not a complete repository\n",
            map.kind
        );
        for id in &map.tips {
            writeln!(out, "%% Pinned tip: {id}").unwrap();
        }
        if let Some(id) = &map.excluded_base {
            writeln!(out, "%% Pinned excluded base: {id}").unwrap();
        }
        writeln!(
            out,
            "%% Scope revision: {} | excluded base: {} | literal path: {}",
            escaped(map.scope.revision.as_bytes()),
            escaped(map.scope.base.as_bytes()),
            escaped(map.scope.path.as_ref().map_or(b"", RepoPath::as_bytes))
        )
        .unwrap();
        writeln!(
            out,
            "%% Loaded commits/records: {} | partial: {} | parents outside view: {}",
            map.scanned, map.limited || self.partial_view, map.boundary_parents
        )
        .unwrap();
        out.push_str("flowchart LR\n");
        for (i, title) in &self.nodes {
            cancel.check()?;
            writeln!(out, "  n{i}[\"{}\"]", escaped(title.as_bytes())).unwrap();
        }
        for e in &self.edges {
            cancel.check()?;
            let arrow = if e.directed { "-->" } else { "---" };
            writeln!(out, "  n{} {arrow}|{}| n{}", e.from, e.label, e.to).unwrap();
        }
        cancel.check()?;
        Ok(out)
    }
}
pub fn map_mermaid(
    map: &RepositoryMap,
    visible: &[usize],
    links: &[MapLink],
    cancel: &CancellationToken,
) -> Result<String> {
    MermaidGraph::from_map(map, visible, links, cancel)?.source(map, cancel)
}
fn escaped(bytes: &[u8]) -> String {
    let mut out = String::new();
    for ch in String::from_utf8_lossy(bytes).chars() {
        if ch.is_control() {
            out.push(' ');
        } else if ch.is_ascii_punctuation()
            && !matches!(ch, '_' | '-' | '.' | '/' | ':' | '@' | '+')
        {
            write!(out, "#{};", ch as u32).unwrap();
        } else {
            out.push(ch);
        }
    }
    out
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn preview_labels_and_connections_match_the_generated_flowchart() {
        let cancel = CancellationToken::new();
        let nodes = [
            Ok((4, "入門\"\nclick <tag>".into())),
            Ok((19, "end".into())),
        ];
        let links = [
            (4, 19, MapLinkKind::SharedFiles, 2),
            (19, 4, MapLinkKind::DependsOn, 1),
            (4, 99, MapLinkKind::Contains, 1),
        ];
        let graph = MermaidGraph::from_view(
            MapKind::Modules,
            nodes.into_iter(),
            links.into_iter(),
            &cancel,
        )
        .unwrap();
        assert_eq!(graph.nodes()[0].1, "入門\" click <tag>");
        assert_eq!(graph.edges().len(), 2);
        let (shared, uses) = (&graph.edges()[0], &graph.edges()[1]);
        assert!(!shared.directed);
        assert!(uses.directed);
        assert_eq!(
            (shared.from, shared.to, shared.label.as_str()),
            (4, 19, "shared files (2)")
        );
        let text = graph.source(&RepositoryMap::default(), &cancel).unwrap();
        assert!(text.contains("n4[\"入門#34; click #60;tag#62;\"]"));
        assert!(text.contains("n4 ---|shared files (2)| n19\n  n19 -->|uses| n4"));
        assert!(!text.contains("n99"));
    }

    #[test]
    fn exports_only_selected_edges_and_escapes_repository_text() {
        let map = RepositoryMap {
            nodes: vec![
                node(
                    MapNodeKind::File,
                    b"a".to_vec(),
                    "結果 🚀 é\"]\nclick n0 \"https://example.invalid\"\n%%{init: <script>}"
                        .as_bytes()
                        .to_vec(),
                    vec![],
                ),
                node(MapNodeKind::File, b"b".to_vec(), b"end".to_vec(), vec![]),
            ],
            ..Default::default()
        };
        let edges = vec![link(0, 1, MapLinkKind::Contains)];
        let text = map_mermaid(&map, &[0], &edges, &CancellationToken::new()).unwrap();
        assert!(text.contains("結果 🚀 é#34;#93;"));
        assert!(!text.contains("\nclick ") && !text.contains("<script>") && !text.contains("%%{"));
        assert!(!text.contains("n1[\"") && !text.contains(" -->"));
        let text = map_mermaid(&map, &[0, 1], &edges, &CancellationToken::new()).unwrap();
        assert!(text.contains("n0 -->|contains| n1"));
        // Modules are named by their path in the crate.
        let modules = RepositoryMap {
            kind: MapKind::Modules,
            nodes: vec![
                node(
                    MapNodeKind::Module,
                    b"module:a::util".to_vec(),
                    b"util".to_vec(),
                    vec![],
                ),
                node(
                    MapNodeKind::Module,
                    b"module:b::util".to_vec(),
                    b"util".to_vec(),
                    vec![],
                ),
            ],
            ..Default::default()
        };
        let edges = vec![link(0, 1, MapLinkKind::DependsOn)];
        let text = map_mermaid(&modules, &[0, 1], &edges, &CancellationToken::new()).unwrap();
        assert!(
            text.contains("n0[\"a::util\"]")
                && text.contains("n1[\"b::util\"]")
                && text.contains("-->|uses|"),
            "{text}"
        );
        let cancel = CancellationToken::new();
        cancel.cancel();
        assert!(matches!(
            map_mermaid(&map, &[0], &edges, &cancel),
            Err(Error::Cancelled)
        ));
        assert!(map_mermaid(&map, &[2], &edges, &CancellationToken::new()).is_err());
    }
}
