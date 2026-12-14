//! A working-tree comparison can run clean/process even with --no-ext-diff
//! and --no-textconv. Ask Git for its actual scoped config (including includes
//! and linked worktrees) on each conversion, never cache a decision from open.
use super::*;
use std::collections::BTreeSet;

impl Runner {
    pub(super) fn protect_filters(
        &self,
        command: &mut Command,
        cwd: &Path,
        arguments: &[OsString],
        cancel: &CancellationToken,
        writing: bool,
    ) -> Result<()> {
        let prefix = crate::transport_scope::config_prefix(arguments);
        let verb = arguments.get(prefix).and_then(|arg| arg.to_str()).unwrap_or_default();
        // Metadata/object-only reads need no worktree conversion. In particular
        // the config and rev-parse probes below must never probe recursively.
        if !matches!(verb,
            "status" | "diff" | "diff-files" | "diff-index" | "diff-tree" | "show"
            | "log" | "blame" | "grep" | "hash-object" | "add" | "apply" | "am"
            | "checkout" | "checkout-index" | "switch" | "restore" | "reset"
            | "stash" | "merge" | "merge-tree" | "rebase" | "cherry-pick" | "revert"
            | "pull" | "commit" | "update-index" | "read-tree" | "write-tree" | "mv"
            | "rm" | "worktree" | "submodule" | "bisect" | "difftool" | "ls-files"
        ) && !(verb == "cat-file" && arguments.iter().any(|a| a == "--filters")) {
            return Ok(());
        }
        let mut probe = arguments[..prefix].to_vec();
        probe.extend(args(&[
            "config", "--null", "--includes", "--show-scope", "--get-regexp",
            r"^(filter\..*\.(clean|smudge|process)|rocket\.trustedfilterdirectory)$",
        ]));
        let output = self.run(cwd, &probe, vec![], cancel)?;
        if output.status.code() == Some(1) && output.stdout.is_empty() && output.stderr.is_empty() {
            return Ok(()); // no matching keys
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
                drivers.insert(driver);
            }
        }
        if drivers.is_empty() {
            return Ok(());
        }
        if self.transport_scope.is_none() && !trusted.is_empty() {
            let mut dir = arguments[..prefix].to_vec();
            dir.extend(args(&["rev-parse", "--absolute-git-dir"]));
            let git_dir = self.run(cwd, &dir, vec![], cancel)?.success("resolve filter trust")?;
            let path = git_dir.strip_suffix(b"\n").ok_or_else(invalid)?;
            if trusted.contains(&path) {
                return Ok(());
            }
        }
        if writing {
            // Bypassing a required filter on add/checkout could publish raw
            // content or replace a working file with a pointer.
            return Err(Error::InvalidInput(
                "This repository defines Git filters. Review them before writing, then trust its Git directory in your global rocket.trustedFilterDirectory setting.".into(),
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
}
