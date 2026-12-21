//! A small lexical reader for Python: `import` and `from … import` lines, also those
//! inside functions, and the classes and functions a file declares at its top level.
//! Comments and strings, triple-quoted ones too, are skipped. Nothing is compiled or
//! run, so modules loaded through importlib or a changed sys.path are not followed.
use super::{CancellationToken, ModuleLanguage, OutlineItem, OutlineKind, Result, packages, references::offset};
use packages::{file_name, join, parent};
use std::collections::{HashMap, hash_map::Entry};

/// Import paths in one committed tree. A package initializer wins over a same-named
/// file, and a file wins over a directory without an initializer.
#[derive(Default)]
pub(super) struct Modules<'a> {
    paths: HashMap<&'a [u8], &'a [u8]>,
    /// A top-level package can live below src/ or another source root.
    roots: HashMap<&'a [u8], Option<&'a [u8]>>,
}

impl<'a> Modules<'a> {
    pub(super) fn new(files: impl Iterator<Item = &'a [u8]>, cancel: &CancellationToken) -> Result<Self> {
        let mut index = Self::default();
        for (i, file) in files.enumerate() {
            if i % 512 == 0 { cancel.check()?; }
            if !packages::python_file(file) || packages::skipped(file, ModuleLanguage::Python) { continue; }
            let dir = parent(file);
            let mut ancestor = dir;
            while !ancestor.is_empty() {
                let Entry::Vacant(slot) = index.paths.entry(ancestor) else { break };
                slot.insert(ancestor);
                ancestor = parent(ancestor);
            }
            if file_name(file) == b"__init__.py" {
                index.paths.insert(dir, file);
            } else {
                let stem = file.strip_suffix(b".py").unwrap();
                let target = index.paths.entry(stem).or_insert(file);
                if *target == stem { *target = file; }
            }
        }
        for (&dir, &file) in &index.paths {
            if dir.is_empty() || file_name(file) != b"__init__.py" { continue; }
            let base = parent(dir);
            if base.is_empty() || !index.paths.get(base).is_some_and(|p| file_name(p) == b"__init__.py") {
                index.roots.entry(file_name(dir)).and_modify(|r| *r = None).or_insert(Some(base));
            }
        }
        Ok(index)
    }

    pub(super) fn base<'b>(&'b self, caller: &'b [u8], folder: &'b [u8], package: bool, import: &Import<'_>) -> Option<&'b [u8]> {
        if import.level > 0 {
            let mut base = parent(caller);
            for _ in 1..import.level {
                if base == folder || base.is_empty() { return None; }
                base = parent(base);
            }
            return Some(base);
        }
        let first = import.module.first()?.as_bytes();
        let nearby = if package { parent(folder) } else { parent(caller) };
        let has_first = |base| self.paths.contains_key(join(base, first).as_slice());
        if has_first(nearby) { return Some(nearby); }
        if !package && nearby != folder && has_first(folder) { return Some(folder); }
        self.roots.get(first).copied().unwrap_or_else(|| self.paths.contains_key(first).then_some(b""))
    }

    pub(super) fn locate(&self, base: &[u8], parts: &[&str]) -> Option<&'a [u8]> {
        if parts.is_empty() { return self.paths.get(base).copied(); }
        let mut path = base.to_vec();
        for (i, part) in parts.iter().enumerate() {
            if !path.is_empty() { path.push(b'/'); }
            path.extend_from_slice(part.as_bytes());
            if i + 1 < parts.len() && directory(self.paths.get(path.as_slice())?).is_none() { return None; }
        }
        self.paths.get(path.as_slice()).copied()
    }
}

pub(super) fn directory(target: &[u8]) -> Option<&[u8]> {
    if file_name(target) == b"__init__.py" { Some(parent(target)) }
    else { (!packages::python_file(target)).then_some(target) }
}

/// One logical line: brackets and backslashes join physical lines into one.
struct Line<'a> {
    indent: usize,
    /// Names and punctuation borrow the written text. A literal occupies one empty token.
    tokens: Vec<&'a str>,
}

/// What one file imports and declares.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts<'a> {
    pub imports: Vec<Import<'a>>,
    pub outline: Vec<OutlineItem>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Import<'a> {
    /// The dots of a relative import (`from ..core import x` has 2); 0 otherwise.
    pub level: usize,
    /// The module path after the dots: `email.mime` is `["email", "mime"]`.
    pub module: Vec<&'a str>,
    /// `from … import a, b` takes a and b, `*` everything; `import a.b` takes none.
    pub names: Vec<&'a str>,
    /// The written module path (relative dots included) on its physical source line.
    pub spelling: &'a str,
}

fn name_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}
fn name_part(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}
/// A string literal whose quote is at `c[i]`: its length. Triple-quoted strings run
/// across lines; others end at their line.
fn string(c: &[u8], i: usize) -> usize {
    let q = c[i];
    let triple = c.get(i + 1) == Some(&q) && c.get(i + 2) == Some(&q);
    let mut j = if triple { i + 3 } else { i + 1 };
    while j < c.len() {
        match c[j] {
            b'\\' if c.get(j + 1..j + 3) == Some(b"\r\n") => j += 3,
            b'\\' => j += 2,
            x if x == q && (!triple || c.get(j + 1) == Some(&q) && c.get(j + 2) == Some(&q)) => return j + (if triple { 3 } else { 1 }) - i,
            b'\n' if !triple => return j - i,
            _ => j += 1,
        }
    }
    c.len() - i
}

fn lines(source: &str) -> Vec<Line<'_>> {
    let c = source.as_bytes();
    let mut out = Vec::new();
    let mut tokens = Vec::new();
    let mut indent = 0;
    let mut start = true;
    let mut brackets = 0usize;
    let mut i = 0;
    while i < c.len() {
        if start {
            let mut column = 0;
            while i < c.len() && matches!(c[i], b' ' | b'\t' | b'\x0c') {
                column = if c[i] == b'\t' { column + 8 - column % 8 } else { column + 1 };
                i += 1;
            }
            match c.get(i) {
                None => break,
                Some(b'\n' | b'\r') => {
                    i += 1;
                    continue;
                }
                Some(b'#') => {
                    while i < c.len() && c[i] != b'\n' {
                        i += 1;
                    }
                    continue;
                }
                _ => {}
            }
            indent = column;
            start = false;
        }
        let x = source[i..].chars().next().unwrap();
        match x {
            '\n' => {
                if brackets == 0 {
                    if !tokens.is_empty() {
                        out.push(Line {
                            indent,
                            tokens: std::mem::take(&mut tokens),
                        });
                    }
                    start = true;
                }
                i += 1;
            }
            // A backslash at the end of a line joins the next one, with \n or \r\n.
            '\\' if c.get(i + 1) == Some(&b'\n') => i += 2,
            '\\' if c.get(i + 1..i + 3) == Some(b"\r\n") => i += 3,
            '#' => {
                while i < c.len() && c[i] != b'\n' {
                    i += 1;
                }
            }
            '\'' | '"' => {
                i += string(c, i);
                tokens.push("");
            }
            _ if name_start(x) || x.is_ascii_digit() => {
                let begin = i;
                let number = x.is_ascii_digit();
                i += source[i..].find(|ch| !(name_part(ch) || number && ch == '.')).unwrap_or(c.len() - i);
                let word = &source[begin..i];
                // r"…", b'…', f"…", rb'…' and the like.
                if word.len() <= 2 && word.chars().all(|p| "rRbBuUfF".contains(p)) && matches!(c.get(i), Some(b'\'' | b'"')) {
                    i += string(c, i);
                    tokens.push("");
                } else {
                    tokens.push(if number { "" } else { word });
                }
            }
            _ if x.is_whitespace() => i += x.len_utf8(),
            _ => {
                match x {
                    '(' | '[' | '{' => brackets += 1,
                    ')' | ']' | '}' => brackets = brackets.saturating_sub(1),
                    _ => {}
                }
                let end = i + x.len_utf8();
                tokens.push(&source[i..end]);
                i = end;
            }
        }
    }
    if !tokens.is_empty() {
        out.push(Line { indent, tokens });
    }
    out
}

/// Reads one file.
pub(super) fn read(source: &str) -> Facts<'_> {
    // A byte-order mark is no part of the first line.
    let source = source.strip_prefix('﻿').unwrap_or(source);
    let mut facts = Facts::default();
    let mut class: Option<(usize, Option<usize>)> = None;
    for line in lines(source) {
        // Statements a `;` joins on one line, and the one after a `:` (`if x: import y`).
        for statement in line.tokens.split(|t| *t == ";") {
            let Some(at) = statement.iter().position(|&t| matches!(t, "import" | "from")) else { continue };
            let mut head = &statement[..at];
            if let Some(before_lazy) = head.strip_suffix(&["lazy"]) {
                if statement.last() == Some(&"*") { continue; }
                head = before_lazy;
            }
            if head.is_empty() || head.last() == Some(&":") {
                facts.imports.extend(imports(source, &statement[at..]));
            }
        }
        // The class whose body this line is in counts its functions.
        if line.indent == 0 {
            class = None;
        } else if let Some((at, body)) = class.as_mut() {
            let indent = *body.get_or_insert(line.indent);
            let def = matches!(line.tokens.as_slice(), ["def", ..] | ["async", "def", ..]);
            if def && line.indent == indent {
                facts.outline[*at].functions += 1;
            }
            continue;
        }
        // Only the file's own top level: a function inside a function or an `if` is not listed.
        if line.indent != 0 {
            continue;
        }
        let (kind, name) = match line.tokens.as_slice() {
            ["class", n, ..] if identifier(n) => (OutlineKind::Class, n),
            ["def", n, ..] | ["async", "def", n, ..] if identifier(n) => (OutlineKind::Function, n),
            _ => continue,
        };
        if facts.outline.len() >= 4096 {
            continue;
        }
        if kind == OutlineKind::Class {
            class = Some((facts.outline.len(), None));
        }
        facts.outline.push(OutlineItem {
            kind,
            name: name.as_bytes().to_vec(),
            visibility: Vec::new(),
            exported: !name.starts_with('_'),
            of_trait: None,
            functions: 0,
        });
    }
    facts
}

fn identifier(token: &str) -> bool {
    token.chars().next().is_some_and(name_start) && !matches!(token, "as" | "from" | "import")
}

fn unaliased<'t, 's>(tokens: &'t [&'s str]) -> &'t [&'s str] {
    match tokens {
        [path @ .., "as", alias] if identifier(alias) => path,
        _ => tokens,
    }
}

fn dotted<'a>(tokens: &[&'a str]) -> Option<Vec<&'a str>> {
    if tokens.len().is_multiple_of(2) || !tokens.iter().skip(1).step_by(2).all(|&t| t == ".") {
        return None;
    }
    tokens.iter().step_by(2).map(|&part| identifier(part).then_some(part)).collect()
}

/// Highlight a dotted path as written. A path continued across lines opens on its final component.
fn spelling<'a>(source: &'a str, path: &[&'a str]) -> &'a str {
    let last = path[path.len() - 1];
    let written = &source[offset(source, path[0])..offset(source, last) + last.len()];
    if written.contains('\n') { last } else { written }
}

/// One `import …` or `from … import …` statement.
fn imports<'a>(source: &'a str, tokens: &[&'a str]) -> Vec<Import<'a>> {
    if let ["import", list @ ..] = tokens {
        return list.split(|&t| t == ",").map(|item| {
            let path = unaliased(item);
            Some(Import { level: 0, module: dotted(path)?, names: Vec::new(), spelling: spelling(source, path) })
        }).collect::<Option<_>>().unwrap_or_default();
    }
    let ["from", rest @ ..] = tokens else { return Vec::new() };
    let Some(end) = rest.iter().position(|&t| t == "import") else { return Vec::new() };
    let path = &rest[..end];
    if path.is_empty() { return Vec::new(); }
    let level = path.iter().take_while(|&&t| t == ".").count();
    let module = if level == path.len() { Vec::new() }
        else if let Some(parts) = dotted(&path[level..]) { parts }
        else { return Vec::new() };
    let list = &rest[end + 1..];
    let names = if let ["*"] = list {
        list.to_vec()
    } else {
        let list = match list {
            ["(", inner @ .., ")"] => inner.strip_suffix(&[","]).unwrap_or(inner),
            _ => list,
        };
        let mut names = Vec::new();
        for item in list.split(|&t| t == ",") {
            let [name] = unaliased(item) else { return Vec::new() };
            if !identifier(name) { return Vec::new(); }
            names.push(*name);
        }
        names
    };
    vec![Import { level, module, names, spelling: spelling(source, path) }]
}

#[cfg(test)]
mod tests {
    use super::*;

    fn found(source: &str) -> Vec<(usize, String, Vec<String>)> {
        read(source).imports.into_iter().map(|i| (i.level, i.module.join("."), i.names.into_iter().map(str::to_owned).collect())).collect()
    }
    fn row(level: usize, module: &str, names: &[&str]) -> (usize, String, Vec<String>) {
        (level, module.to_owned(), names.iter().map(|n| n.to_string()).collect())
    }

    #[test]
    fn imports_absolute_relative_and_inside_functions() {
        let found = found(
            "\"\"\"A docstring: import fake\nfrom fake import nothing\n\"\"\"\nimport re, email.utils as u\nfrom email import errors, charset as _charset\nfrom . import base64mime\nfrom ..core.parts import (\n    Part,\n    Other as O,\n)\nfrom .mime import *\nimport x; import y\ndef f():\n    from email.generator import Generator  # import inside a function\n    s = 'import not_this'\n    return r\"from raw import nope\"\nif TYPE_CHECKING: import typing_only\nfrom __future__ import annotations\n",
        );
        assert_eq!(
            found,
            [
                row(0, "re", &[]),
                row(0, "email.utils", &[]),
                row(0, "email", &["errors", "charset"]),
                row(1, "", &["base64mime"]),
                row(2, "core.parts", &["Part", "Other"]),
                row(1, "mime", &["*"]),
                row(0, "x", &[]),
                row(0, "y", &[]),
                row(0, "email.generator", &["Generator"]),
                row(0, "typing_only", &[]),
                row(0, "__future__", &["annotations"]),
            ]
        );
    }

    #[test]
    fn continued_strings_hide_import_examples_with_lf_and_crlf() {
        for newline in ["\n", "\r\n"] {
            let source = ["example = \"text\\", "import phantom; quoted text\"", "import actual"].join(newline);
            assert_eq!(found(&source), [row(0, "actual", &[])]);
        }
    }

    #[test]
    fn lazy_and_continued_imports_keep_the_original_spelling() {
        let source = "lazy import lib . view as pane\nfrom lib.\\\n    base import Value\nlazy from . import child\n";
        let facts = read(source);
        let spans: Vec<_> = facts.imports.iter().map(|i| (i.spelling, i.names.as_slice())).collect();
        assert_eq!(spans, [("lib . view", [].as_slice()), ("base", ["Value"].as_slice()), (".", ["child"].as_slice())]);
        assert!(read("lazy from . import *\nfrom . import (\n    child as\n)").imports.is_empty());
    }

    #[test]
    fn the_outline_counts_a_class_functions_and_marks_private_names() {
        let facts = read(
            "import os\n\n@decorator\nclass Message(Base):\n    \"\"\"Doc.\n    def not_a_method(self): pass\n    \"\"\"\n    x = 1\n    def get(self):\n        def inner(): pass\n        return 1\n\n    async def fetch(self): ...\n    @property\n    def size(self): return 2\n\ndef _split(value):\n    pass\n\nasync def run():\n    pass\nclass _Hidden: pass\n",
        );
        let rows: Vec<(OutlineKind, String, bool, usize)> = facts.outline.iter().map(|o| (o.kind, String::from_utf8(o.name.clone()).unwrap(), o.exported, o.functions)).collect();
        assert_eq!(
            rows,
            [
                (OutlineKind::Class, "Message".into(), true, 3),
                (OutlineKind::Function, "_split".into(), false, 0),
                (OutlineKind::Function, "run".into(), true, 0),
                (OutlineKind::Class, "_Hidden".into(), false, 0),
            ]
        );
    }
}
