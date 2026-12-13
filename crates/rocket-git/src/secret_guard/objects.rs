use super::{SecretKind, incomplete, patterns, refusal};
use crate::{
    CancellationToken, Error, Result,
    runner::{Runner, args},
};
use std::{
    collections::{HashSet, VecDeque},
    ffi::OsString,
    io::{BufRead, Read, Write},
    path::Path,
    time::Instant,
};

const OBJECT_LIMIT: usize = 100_000;
const OBJECT_BYTES: usize = 128 * 1024 * 1024;
const INDEX_LIMIT: usize = 8 * 1024 * 1024 + 64 * 1024;
// SHA-256, type, decimal size and separators fit comfortably in 96 bytes.
const HEADER_LIMIT: usize = 96;
const BATCH_COUNT: usize = 64;

pub(super) fn oid(bytes: &[u8]) -> Option<String> {
    if !matches!(bytes.len(), 40 | 64)
        || !bytes.iter().all(u8::is_ascii_hexdigit)
        || bytes.iter().all(|b| *b == b'0')
    {
        return None;
    }
    String::from_utf8(bytes.to_ascii_lowercase()).ok()
}

pub(super) struct Scan<'a> {
    runner: &'a Runner,
    cwd: &'a Path,
    operation: &'static str,
    cancel: &'a CancellationToken,
    started: Instant,
    queue: VecDeque<(String, String)>,
    seen: HashSet<String>,
    bytes: usize,
    byte_limit: usize,
    policy: patterns::Policy,
}
impl<'a> Scan<'a> {
    pub(super) fn new(
        runner: &'a Runner,
        cwd: &'a Path,
        operation: &'static str,
        cancel: &'a CancellationToken,
    ) -> Self {
        Self {
            runner,
            cwd,
            operation,
            cancel,
            started: Instant::now(),
            queue: VecDeque::new(),
            seen: HashSet::new(),
            bytes: 0,
            byte_limit: runner
                .secret_scan_bytes
                .load(std::sync::atomic::Ordering::Acquire),
            policy: patterns::Policy {
                secrets: runner
                    .secret_protection
                    .load(std::sync::atomic::Ordering::Acquire),
                ai_keys: runner
                    .guard_ai_api_keys
                    .load(std::sync::atomic::Ordering::Acquire),
            },
        }
    }
    fn check(&self) -> Result<()> {
        self.cancel.check()?;
        if self.started.elapsed() >= self.runner.limits.timeout {
            return Err(incomplete(self.operation));
        }
        Ok(())
    }
    pub(super) fn read(&self, arguments: &[OsString], input: Vec<u8>) -> Result<Vec<u8>> {
        self.check()?;
        let mut runner = self.runner.clone();
        runner.limits.timeout = runner.limits.timeout.saturating_sub(self.started.elapsed());
        runner.limits.stdout_bytes = runner.limits.stdout_bytes.min(INDEX_LIMIT);
        match runner.run(self.cwd, arguments, input, self.cancel) {
            Ok(output) if output.status.success() => Ok(output.stdout),
            Err(Error::Cancelled) => Err(Error::Cancelled),
            // Never include raw Git errors or partial object contents in a refusal.
            _ => Err(incomplete(self.operation)),
        }
    }
    pub(super) fn resolve(&self, reference: &str) -> Result<String> {
        let bytes = self.read(
            &args(&[
                "--no-replace-objects",
                "rev-parse",
                "--verify",
                "--end-of-options",
                reference,
            ]),
            vec![],
        )?;
        oid(bytes.trim_ascii()).ok_or_else(|| incomplete(self.operation))
    }
    pub(super) fn content(&self, bytes: &[u8], location: String) -> Result<()> {
        self.check()?;
        if let Some((kind, line)) =
            patterns::scan_with_policy(bytes, false, self.policy, &mut || self.check())?
        {
            return Err(refusal(self.operation, kind, location, Some(line)));
        }
        Ok(())
    }
    pub(super) fn message(&self, bytes: &[u8], location: String) -> Result<()> {
        self.check()?;
        if let Some((kind, line)) =
            patterns::scan_with_policy(bytes, true, self.policy, &mut || self.check())?
        {
            return Err(refusal(self.operation, kind, location, Some(line)));
        }
        Ok(())
    }
    pub(super) fn path(&self, path: &[u8]) -> Result<()> {
        self.content(path, "a filename (hidden)".into())?;
        if self.policy.secrets && path.split(|b| *b == b'/').any(patterns::environment_file) {
            return Err(refusal(
                self.operation,
                SecretKind::EnvironmentFile,
                patterns::safe_path(path),
                None,
            ));
        }
        Ok(())
    }
    pub(super) fn enqueue(&mut self, id: String, location: String) -> Result<()> {
        self.check()?;
        if self.seen.insert(id.clone()) {
            if self.seen.len() > OBJECT_LIMIT {
                return Err(incomplete(self.operation));
            }
            self.queue.push_back((id, location));
        }
        Ok(())
    }
    pub(super) fn single(&mut self, id: &str, location: String) -> Result<()> {
        self.queue.push_back((id.to_owned(), location));
        self.walk(false)
    }

    pub(super) fn finish(&mut self) -> Result<()> {
        self.walk(true)
    }

    fn walk(&mut self, follow: bool) -> Result<()> {
        self.check()?;
        if self.queue.is_empty() {
            return Ok(());
        }
        let mut limits = self.runner.limits.clone();
        limits.timeout = limits.timeout.saturating_sub(self.started.elapsed());
        // Two bounded headers and one content terminator per object. This is
        // a stream cap, never a request to allocate the whole scan budget.
        limits.stdout_bytes = self
            .byte_limit
            .saturating_add(OBJECT_LIMIT * (2 * HEADER_LIMIT + 1));
        let runner = self.runner;
        let result =
            runner.read_object_batch(self.cwd, self.cancel, &limits, &mut |input, output| {
                while !self.queue.is_empty() {
                    self.check()?;
                    self.batch(input, output, follow)?;
                }
                Ok(())
            });
        self.cancel.check()?;
        match result {
            Ok(output) if output.status.success() => self.check(),
            Err(e @ (Error::SecretProtection(_) | Error::Cancelled)) => Err(e),
            // Never propagate a Git diagnostic or a partial response containing data.
            _ => Err(incomplete(self.operation)),
        }
    }

    fn batch(
        &mut self,
        input: &mut dyn Write,
        output: &mut dyn BufRead,
        follow: bool,
    ) -> Result<()> {
        let requested: Vec<_> = self
            .queue
            .drain(..self.queue.len().min(BATCH_COUNT))
            .collect();
        let op = self.operation;
        // --buffer holds these short commands until flush. Read every response
        // before sending another request, so neither pipe can block its peer.
        request(input, "info", requested.iter().map(|(id, _)| id), op)?;
        let mut row = Vec::with_capacity(HEADER_LIMIT);
        let mut objects = Vec::with_capacity(requested.len());
        let mut metadata_bytes = 0;
        // Charge the whole batch before requesting any content.
        for (id, location) in requested {
            self.check()?;
            header(output, &mut row, op)?;
            metadata_bytes += row.len() + 1;
            if metadata_bytes > self.runner.limits.stdout_bytes {
                return Err(incomplete(op));
            }
            let fields = row.split(|b| *b == b' ').collect::<Vec<_>>();
            if fields.len() != 3 || fields[0] != id.as_bytes() {
                return Err(incomplete(self.operation));
            }
            let kind = std::str::from_utf8(fields[1])
                .map_err(|_| incomplete(self.operation))?
                .to_owned();
            if !matches!(kind.as_str(), "blob" | "tree" | "commit" | "tag") {
                return Err(incomplete(self.operation));
            }
            let length: usize = std::str::from_utf8(fields[2])
                .ok()
                .and_then(|n| n.parse().ok())
                .ok_or_else(|| incomplete(self.operation))?;
            if length > OBJECT_BYTES {
                return Err(refusal(
                    self.operation,
                    SecretKind::Incomplete,
                    "the 128 MiB per-object limit (independent of the total scan budget)".into(),
                    None,
                ));
            }
            if length > self.byte_limit.saturating_sub(self.bytes) {
                return Err(refusal(
                    self.operation,
                    SecretKind::Incomplete,
                    format!(
                        "the configured {} MiB total Git object scan budget (uncompressed, including reachable history)",
                        self.byte_limit / (1024 * 1024)
                    ),
                    None,
                ));
            }
            self.bytes += length;
            objects.push((id, location, kind, length));
        }
        request(input, "contents", objects.iter().map(|(id, ..)| id), op)?;
        for (id, location, kind, length) in objects {
            self.check()?;
            let bytes = read_object(output, &mut row, &id, &kind, length, op)?;
            let content = bytes.as_slice();
            if kind == "commit" {
                let header_end = content
                    .windows(2)
                    .position(|w| w == b"\n\n")
                    .ok_or_else(|| incomplete(self.operation))?;
                // Only the commit body is prose. Keep object headers strict and
                // use the same message policy for immediate commits, reused
                // amend messages and every historical commit checked on push.
                self.content(&content[..header_end], location.clone())?;
                self.message(
                    &content[header_end + 2..],
                    format!("commit message in {location}"),
                )?;
            } else {
                self.content(content, location)?;
            }
            if follow {
                self.children(&id, &kind, content)?;
            }
        }
        Ok(())
    }
    fn children(&mut self, id: &str, kind: &str, bytes: &[u8]) -> Result<()> {
        match kind {
            "commit" | "tag" => {
                let header_end = bytes
                    .windows(2)
                    .position(|w| w == b"\n\n")
                    .ok_or_else(|| incomplete(self.operation))?;
                let mut target_found = false;
                for line in bytes[..header_end].split(|b| *b == b'\n') {
                    let target = if kind == "commit" {
                        line.strip_prefix(b"tree ")
                    } else {
                        line.strip_prefix(b"object ")
                    };
                    if let Some(target) = target {
                        let child = oid(target).ok_or_else(|| incomplete(self.operation))?;
                        self.enqueue(
                            child.clone(),
                            format!("object {child} referenced by {kind} {id}"),
                        )?;
                        target_found = true;
                    } else if kind == "commit"
                        && let Some(parent) = line.strip_prefix(b"parent ")
                    {
                        let parent = oid(parent).ok_or_else(|| incomplete(self.operation))?;
                        self.enqueue(parent.clone(), format!("commit {parent}"))?;
                    }
                }
                if !target_found {
                    return Err(incomplete(self.operation));
                }
            }
            "tree" => {
                let mut at = 0;
                while at < bytes.len() {
                    self.check()?;
                    let space = bytes[at..]
                        .iter()
                        .position(|b| *b == b' ')
                        .map(|n| n + at)
                        .ok_or_else(|| incomplete(self.operation))?;
                    let nul = bytes[space + 1..]
                        .iter()
                        .position(|b| *b == 0)
                        .map(|n| n + space + 1)
                        .ok_or_else(|| incomplete(self.operation))?;
                    let mode = &bytes[at..space];
                    let name = &bytes[space + 1..nul];
                    if name.is_empty() || name.contains(&b'/') {
                        return Err(incomplete(self.operation));
                    }
                    self.path(name)?;
                    let end = nul + 1 + id.len() / 2;
                    let raw_id = bytes
                        .get(nul + 1..end)
                        .ok_or_else(|| incomplete(self.operation))?;
                    if mode != b"160000" {
                        if !matches!(mode, b"40000" | b"100644" | b"100755" | b"120000") {
                            return Err(incomplete(self.operation));
                        }
                        let child = raw_id
                            .iter()
                            .map(|b| format!("{b:02x}"))
                            .collect::<String>();
                        self.enqueue(
                            child.clone(),
                            format!("{} (object {child})", patterns::safe_path(name)),
                        )?;
                    }
                    at = end;
                }
            }
            "blob" => {}
            _ => return Err(incomplete(self.operation)),
        }
        Ok(())
    }
}

fn request<'a>(
    input: &mut dyn Write,
    verb: &str,
    ids: impl Iterator<Item = &'a String>,
    operation: &'static str,
) -> Result<()> {
    let mut commands = String::new();
    for id in ids {
        commands.push_str(verb);
        commands.push(' ');
        commands.push_str(id);
        commands.push('\n');
    }
    commands.push_str("flush\n");
    input
        .write_all(commands.as_bytes())
        .map_err(|_| incomplete(operation))
}

fn header(output: &mut dyn BufRead, row: &mut Vec<u8>, operation: &'static str) -> Result<()> {
    row.clear();
    output
        .take(HEADER_LIMIT as u64)
        .read_until(b'\n', row)
        .map_err(|_| incomplete(operation))?;
    if row.pop() != Some(b'\n') {
        return Err(incomplete(operation));
    }
    Ok(())
}

/// Only one payload is held at once. Its size was checked against both budgets
/// in the info phase. Verify that Git still agrees before allocating it.
fn read_object(
    output: &mut dyn BufRead,
    row: &mut Vec<u8>,
    id: &str,
    kind: &str,
    length: usize,
    op: &'static str,
) -> Result<Vec<u8>> {
    header(output, row, op)?;
    if row != format!("{id} {kind} {length}").as_bytes() {
        return Err(incomplete(op));
    }
    let mut bytes = vec![0; length + 1];
    output.read_exact(&mut bytes).map_err(|_| incomplete(op))?;
    if bytes.pop() != Some(b'\n') {
        return Err(incomplete(op));
    }
    Ok(bytes)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn batch_replies_require_the_expected_object_and_exact_framing() {
        let read =
            |mut reply: &[u8]| read_object(&mut reply, &mut Vec::new(), "oid", "blob", 3, "push");
        assert_eq!(read(b"oid blob 3\nx\0y\n").unwrap(), b"x\0y");
        for invalid in [
            b"oid missing\n".as_slice(),
            b"other blob 3\nabc\n",
            b"oid tree 3\nabc\n",
            b"oid blob 4\nabc\n",
            b"oid blob 3",
            b"oid blob 3\nab\n",
            b"oid blob 3\nabc!",
        ] {
            let Err(Error::SecretProtection(failure)) = read(invalid) else {
                panic!("malformed reply did not stop the scan")
            };
            assert_eq!(failure.kind, SecretKind::Incomplete);
        }
        let mut long = [b'x'; HEADER_LIMIT + 1].as_slice();
        assert!(header(&mut long, &mut Vec::new(), "push").is_err());
        assert_eq!(long.len(), 1);
    }
}
