//! A working-tree comparison can run clean/process even with --no-ext-diff
//! and --no-textconv. Ask Git for its actual scoped config (including includes
//! and linked worktrees) on each conversion, never cache a decision from open.
use super::*;
use crate::{GitClient, RepoPath, SubmoduleFailure, submodules};
use std::collections::BTreeSet;

// Only inspect the index. Never ask Git to visit a child before checking its config.
const INDEX: &[&str] = &[
    "ls-files", "--cached", "--no-recurse-submodules", "-z", "--format=%(objectmode) %(path)",
];

impl Runner {
    pub(super) fn protect_filters(
        &self,
        command: &mut Command,
        cwd: &Path,
        arguments: &[OsString],
        cancel: &CancellationToken,
        writing: bool,
    ) -> Result<()> {
        let (prefix, command_args) = arguments.split_at(crate::transport_scope::config_prefix(arguments));
        let verb = command_args.first().and_then(|arg| arg.to_str()).unwrap_or_default();
        // The index, config and rev-parse probes must never probe recursively.
        let check_children = match verb {
            "ls-files" if command_args == INDEX => return Ok(()),
            "cat-file" if command_args.iter().any(|a| a == "--filters") => false,
            "diff-tree" | "show" | "log" | "blame" | "grep" | "hash-object"
            | "checkout-index" | "merge-tree" | "write-tree" | "ls-files" => false,
            "status" | "diff" | "diff-files" | "diff-index" | "difftool" | "add"
            | "apply" | "am" | "checkout" | "switch" | "restore" | "reset" | "stash"
            | "merge" | "rebase" | "cherry-pick" | "revert" | "pull" | "commit"
            | "update-index" | "read-tree" | "mv" | "rm" | "worktree" | "submodule" | "bisect" => true,
            _ => return Ok(()),
        };
        let mut drivers = self.untrusted_filters(cwd, prefix, cancel)?;
        // Status and working-tree diffs can start another Git process in a gitlink,
        // even when the parent has no drivers and no .gitmodules file. Children
        // inherit our command-line overrides, but have their own trust decisions.
        if check_children {
            self.submodule_filters(cwd, prefix, cancel, &mut drivers)?;
        }
        if drivers.is_empty() {
            return Ok(());
        }
        if writing {
            // Bypassing a required filter on add/checkout could publish raw
            // content or replace a working file with a pointer.
            return Err(Error::InvalidInput(
                "This repository or a submodule defines Git filters. Review each affected Git directory before trusting it in your global rocket.trustedFilterDirectory setting.".into(),
            ));
        }
        for driver in drivers {
            // --config-env splits on the LAST '='. The subsection is case
            // sensitive and can contain dots, spaces and '='.
            for field in ["clean", "smudge", "process"] {
                command.arg(format!("--config-env={driver}.{field}={EMPTY_CONFIG_ENV}"));
            }
            command.arg(format!("--config-env={driver}.required={FALSE_CONFIG_ENV}"));
        }
        Ok(())
    }

    fn submodule_filters(
        &self,
        cwd: &Path,
        prefix: &[OsString],
        cancel: &CancellationToken,
        drivers: &mut BTreeSet<String>,
    ) -> Result<()> {
        let mut pending = vec![(cwd.to_owned(), prefix, 0)];
        let mut remaining = submodules::LIMIT;
        while let Some((directory, options, depth)) = pending.pop() {
            let mut query = options.to_vec();
            query.extend(args(INDEX));
            let index = self.run(&directory, &query, vec![], cancel)?.success("inspect gitlinks")?;
            let mut paths = index.split(|b| *b == 0)
                .filter_map(|record| record.strip_prefix(b"160000 ")).peekable();
            if paths.peek().is_none() {
                continue;
            }
            // Reuse the submodule manager's path, worktree and admin-directory checks.
            let parent = GitClient::from_runner(self.clone()).open(&directory, cancel)?;
            let mut previous = None;
            for path in paths {
                cancel.check()?;
                if previous == Some(path) {
                    continue; // Multiple conflict stages for the same gitlink.
                }
                previous = Some(path);
                if remaining == 0 || depth >= submodules::DEPTH {
                    return Err(Error::Submodule(SubmoduleFailure::Limit));
                }
                remaining -= 1;
                if let Some(child) = parent.submodule_read_repository(&RepoPath::new(path)?, cancel)? {
                    drivers.extend(self.untrusted_filters(child.cwd(), &[], cancel)?);
                    pending.push((child.cwd().to_owned(), &[], depth + 1));
                }
            }
        }
        Ok(())
    }

    fn untrusted_filters(
        &self,
        cwd: &Path,
        prefix: &[OsString],
        cancel: &CancellationToken,
    ) -> Result<BTreeSet<String>> {
        let mut probe = prefix.to_vec();
        probe.extend(args(&[
            "config", "--null", "--includes", "--show-scope", "--get-regexp",
            r"^(filter\..*\.(clean|smudge|process)|rocket\.trustedfilterdirectory)$",
        ]));
        let output = self.run(cwd, &probe, vec![], cancel)?;
        if output.status.code() == Some(1) && output.stdout.is_empty() && output.stderr.is_empty() {
            return Ok(BTreeSet::new()); // no matching keys
        }
        let config = output.success("inspect repository filters")?;
        let invalid = || Error::InvalidInput("Cannot safely read this repository's Git filters.".into());
        let mut fields = config.strip_suffix(&[0]).ok_or_else(invalid)?.split(|b| *b == 0);
        let mut drivers = BTreeSet::new();
        let mut trusted = Vec::new();
        while let Some(scope) = fields.next() {
            let record = fields.next().ok_or_else(invalid)?;
            let mut parts = record.splitn(2, |b| *b == b'\n');
            let key = parts.next().unwrap();
            let value = parts.next().unwrap_or_default();
            if key == b"rocket.trustedfilterdirectory" {
                if matches!(scope, b"global" | b"system") && !value.is_empty() {
                    trusted.push(value);
                }
            } else if matches!(scope, b"local" | b"worktree") {
                let key = std::str::from_utf8(key).map_err(|_| invalid())?;
                let (driver, field) = key.rsplit_once('.').ok_or_else(invalid)?;
                if !driver.starts_with("filter.") || !matches!(field, "clean" | "process" | "smudge")
                    || driver.chars().any(char::is_control)
                {
                    return Err(invalid());
                }
                drivers.insert(driver.to_owned());
            }
        }
        if !drivers.is_empty() && self.transport_scope.is_none() && !trusted.is_empty() {
            let mut dir = prefix.to_vec();
            dir.extend(args(&["rev-parse", "--absolute-git-dir"]));
            let git_dir = self.run(cwd, &dir, vec![], cancel)?.success("resolve filter trust")?;
            let path = git_dir.strip_suffix(b"\n").ok_or_else(invalid)?;
            if trusted.contains(&path) {
                drivers.clear();
            }
        }
        Ok(drivers)
    }
}
