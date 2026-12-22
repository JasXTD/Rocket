//! One bounded cache for parsed bytes and read-only history displays.
use super::{FilePatch, Patch};
use rocket_git::ObjectId;
use std::{collections::VecDeque, sync::Mutex};

const MAX_ENTRIES: usize = 8;
const MAX_BYTES: usize = 32 * 1024 * 1024;

#[derive(Default)]
pub(crate) struct Cache(Mutex<Entries>);

#[derive(Default)]
struct Entries {
    items: VecDeque<Entry>,
    bytes: usize,
}

/// Tab IDs are unique for the life of the app. Every new snapshot advances
/// the refresh count, including a manual refresh of an unchanged HEAD.
#[derive(PartialEq)]
pub(crate) struct CommitKey {
    pub tab: u64,
    pub refresh: u64,
    pub commit: ObjectId,
}

#[derive(PartialEq)]
enum Source {
    Bytes(Vec<u8>),
    Commit(CommitKey),
}

struct Entry {
    source: Source,
    files: Vec<FilePatch>,
    limited: bool,
    bytes: usize,
}

impl Cache {
    #[cfg(test)]
    fn parse(&self, source: &[u8]) -> Patch {
        self.parse_cancellable(source, &Default::default()).unwrap()
    }

    pub fn parse_cancellable(
        &self,
        source: &[u8],
        cancel: &rocket_git::CancellationToken,
    ) -> rocket_git::Result<Patch> {
        cancel.check()?;
        // Only exact bytes hit. Metadata, images, submodules and sealed reviews
        // are attached by the caller from this request's fresh repository reads.
        if let Some(patch) = self.lookup(|s| matches!(s, Source::Bytes(bytes) if bytes == source)) {
            return Ok(patch);
        }
        // Parsing does not hold the shared lock: other tabs can read concurrently.
        let patch = Patch::parse_cancellable(source, cancel)?;
        let bytes = source.len() + display_bytes(&patch.files);
        if bytes <= MAX_BYTES {
            self.insert(Source::Bytes(source.to_vec()), &patch, bytes);
        }
        Ok(patch)
    }

    pub fn commit(&self, key: &CommitKey) -> Option<Patch> {
        let mut patch = self.lookup(|s| matches!(s, Source::Commit(k) if k == key))?;
        patch.command_commit = Some(key.commit.clone());
        Some(patch)
    }

    pub fn remember_commit(&self, key: CommitKey, patch: &Patch) {
        // Images and gitlinks may need fresh local data or a download. Never
        // reuse a partial result, a sealed change review or its write authority.
        if patch.limited || patch.review.is_some() || patch.notice.is_some()
            || patch.command_commit.as_ref() != Some(&key.commit)
            || patch.files.iter().any(|f| f.image.is_some() || f.submodule.is_some())
        {
            return;
        }
        let bytes = key.commit.as_str().len() + display_bytes(&patch.files);
        if bytes <= MAX_BYTES {
            self.insert(Source::Commit(key), patch, bytes);
        }
    }

    fn insert(&self, source: Source, patch: &Patch, bytes: usize) {
        let Ok(mut entries) = self.0.lock() else { return };
        if entries.items.iter().any(|entry| entry.source == source) {
            return;
        }
        while entries.items.len() >= MAX_ENTRIES || entries.bytes + bytes > MAX_BYTES {
            let Some(entry) = entries.items.pop_front() else { return };
            entries.bytes -= entry.bytes;
        }
        entries.bytes += bytes;
        entries.items.push_back(Entry {
            source,
            files: patch.files.clone(),
            limited: patch.limited,
            bytes,
        });
    }

    fn lookup(&self, matches: impl Fn(&Source) -> bool) -> Option<Patch> {
        // Cache failures only disable reuse; the authoritative read still runs.
        let mut entries = self.0.lock().ok()?;
        let index = entries
            .items
            .iter()
            .position(|entry| matches(&entry.source))?;
        let entry = entries.items.remove(index)?;
        let mut patch = Patch {
            files: entry.files.clone(),
            limited: entry.limited,
            ..Default::default()
        };
        // Search/word workers are scoped to each displayed patch. Reusing text
        // must not reuse a cancelled worker's generation or selection state.
        patch.assign_ids();
        entries.items.push_back(entry);
        Some(patch)
    }
}

fn display_bytes(files: &[FilePatch]) -> usize {
    std::mem::size_of_val(files)
        + files
            .iter()
            .map(|file| {
                file.label.capacity()
                    + file.command_path.as_ref().map_or(0, |p| p.as_bytes().len())
                    + file.lines.capacity() * std::mem::size_of::<super::Line>()
                    + file
                        .lines
                        .iter()
                        .map(|line| {
                            line.text.capacity()
                                + line.syntax.capacity()
                                    * std::mem::size_of::<crate::diff_tools::Span>()
                        })
                        .sum::<usize>()
                    + file.visible.capacity() * std::mem::size_of::<usize>()
                    + file.split.capacity() * std::mem::size_of::<(Option<usize>, Option<usize>)>()
                    // Each overview uses at most one byte per row.
                    + file.overview.iter().map(|o| o.rows).sum::<usize>()
            })
            .sum::<usize>()
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::Arc;

    fn source(value: &str) -> Vec<u8> {
        format!("diff --git a/a.rs b/a.rs\n--- a/a.rs\n+++ b/a.rs\n@@ -1 +1 @@\n-old\n+{value}\n")
            .into_bytes()
    }

    #[test]
    fn exact_bytes_share_display_data_but_never_selection_or_metadata() {
        let cache = Cache::default();
        let bytes = source("你好");
        let mut first = cache.parse(&bytes);
        first.selected.insert(5);
        first.notice = Some("private review notice".into());
        first.files[0].widths = [999.0, 999.0];
        let second = cache.parse(&bytes);
        assert!(Arc::ptr_eq(&first.files[0].lines, &second.files[0].lines));
        assert_ne!(first.files[0].id, second.files[0].id);
        assert!(second.selected.is_empty());
        assert!(second.notice.is_none() && second.review.is_none());
        assert!(second.files[0].command_path.is_none());
        assert_eq!(second.files[0].widths, [0.0, 0.0]);
        let changed = cache.parse(&source("changed"));
        assert!(!Arc::ptr_eq(&first.files[0].lines, &changed.files[0].lines));
        assert!(
            changed.files[0]
                .lines
                .iter()
                .any(|line| line.text == "+changed")
        );
    }

    #[test]
    fn commit_entries_are_isolated_from_other_tabs_refreshes_and_byte_reads() {
        let cache = Cache::default();
        let bytes = source("hello");
        let commit = ObjectId::parse(&"a".repeat(40)).unwrap();
        let key = |tab, refresh| CommitKey { tab, refresh, commit: commit.clone() };
        let mut first = Patch::parse(&bytes);
        first.command_commit = Some(commit.clone());
        first.files[0].command_path = Some(rocket_git::RepoPath::new("a.rs").unwrap());
        first.limited = true;
        cache.remember_commit(key(1, 2), &first);
        assert!(cache.commit(&key(1, 2)).is_none());
        first.limited = false;
        cache.remember_commit(key(1, 2), &first);
        assert!(cache.commit(&key(2, 2)).is_none());
        assert!(cache.commit(&key(1, 3)).is_none());
        let hit = cache.commit(&key(1, 2)).unwrap();
        assert_eq!(hit.command_commit, first.command_commit);
        assert_eq!(hit.files[0].command_path, first.files[0].command_path);
        assert_ne!(hit.files[0].id, first.files[0].id);
        let unbound = cache.parse(&bytes);
        assert!(unbound.command_commit.is_none() && unbound.files[0].command_path.is_none());
        let cancel = rocket_git::CancellationToken::new();
        cancel.cancel();
        assert!(matches!(cache.parse_cancellable(&bytes, &cancel), Err(rocket_git::Error::Cancelled)));
    }

    #[test]
    fn recently_used_entries_survive_and_limits_bound_retention() {
        let cache = Cache::default();
        let first = cache.parse(&source("first"));
        let old = cache.parse(&source("old"));
        for n in 2..MAX_ENTRIES {
            cache.parse(&source(&n.to_string()));
        }
        cache.parse(&source("first"));
        cache.parse(&source("new"));
        assert!(Arc::ptr_eq(
            &first.files[0].lines,
            &cache.parse(&source("first")).files[0].lines
        ));
        assert!(!Arc::ptr_eq(
            &old.files[0].lines,
            &cache.parse(&source("old")).files[0].lines
        ));
        let entries = cache.0.lock().unwrap();
        assert_eq!(entries.items.len(), MAX_ENTRIES);
        assert!(entries.bytes <= MAX_BYTES);
    }

    #[test]
    fn byte_budget_evicts_before_the_entry_limit() {
        let cache = Cache::default();
        for n in 0..5 {
            let mut bytes = vec![b'x'; 9 * 1024 * 1024];
            bytes[0] = b'0' + n;
            assert!(cache.parse(&bytes).limited);
            let entries = cache.0.lock().unwrap();
            assert!(entries.bytes <= MAX_BYTES);
            assert!(entries.items.len() < MAX_ENTRIES);
        }
        assert_eq!(cache.0.lock().unwrap().items.len(), 3);
    }

    #[test]
    fn oversized_input_is_displayed_without_retaining_it() {
        let cache = Cache::default();
        let patch = cache.parse(&vec![b'x'; MAX_BYTES + 1]);
        assert!(patch.limited);
        assert!(!patch.files.is_empty());
        assert!(cache.0.lock().unwrap().items.is_empty());
    }
}
