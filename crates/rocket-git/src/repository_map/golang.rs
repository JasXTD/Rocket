//! A small lexical reader for Go: the package clause, the imports, the names used
//! through each import (`http.Client`) and the types and functions a file declares at
//! its top level, with each method counted on its type. Comments, strings and runes are
//! skipped. Build constraints other than `//go:build ignore` are not evaluated, so files
//! for every platform are read together.
use super::{OutlineItem, OutlineKind, packages, references::{SourceLines, SourceLocation}};
use std::collections::{BTreeMap, HashMap};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token<'a> {
    Ident(String),
    Str(&'a str, char),
    /// A number or a rune.
    Value,
    Punct(char),
}

/// What one file declares and imports.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts {
    /// The package clause's name.
    pub package: Option<String>,
    /// `//go:build ignore`: a program kept beside the package, never built with it.
    pub ignored: bool,
    pub imports: Vec<Import>,
    /// `X.Name` pairs: the names used through each import's name.
    pub selectors: Vec<(String, String)>,
    /// Types and functions at the top level, in order.
    pub outline: Vec<OutlineItem>,
    /// The type of each method's receiver.
    pub methods: Vec<String>,
}
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Import {
    pub path: String,
    pub site: SourceLocation,
    /// The name it is imported as: a name, `_` or `.`.
    pub alias: Option<String>,
}

/// `X.Name` pairs kept per file.
const SELECTORS: usize = 100_000;

fn ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}
fn ident_part(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}
pub(super) fn exported(name: &str) -> bool {
    name.chars().next().is_some_and(char::is_uppercase)
}

/// The module declarations and production package directories in the selected commit.
#[derive(Default)]
pub(super) struct Modules<'a> {
    names: HashMap<&'a [u8], String>,
    roots: HashMap<String, Option<&'a [u8]>>,
    owners: HashMap<&'a [u8], &'a [u8]>,
}

impl<'a> Modules<'a> {
    pub(super) fn new(groups: &'a [packages::Found], manifests: &BTreeMap<Vec<u8>, String>) -> Self {
        let mut result = Self::default();
        for group in groups.iter().filter(|g| g.language == super::ModuleLanguage::Go) {
            let Some(name) = group.manifest.as_ref().and_then(|m| manifests.get(m)).and_then(|s| packages::go_module(s)) else { continue };
            let folder = group.folder.as_slice();
            result.roots.entry(name.clone()).and_modify(|root| *root = None).or_insert(Some(folder));
            result.names.insert(folder, name);
            for file in &group.files { result.owners.insert(packages::parent(file), folder); }
        }
        result
    }

    pub(super) fn name(&self, folder: &[u8]) -> &str {
        self.names.get(folder).map_or("", String::as_str)
    }

    /// Prefer the longest declared module prefix. An ambiguous declaration cannot select a checkout.
    pub(super) fn resolve(&self, import: &str) -> Option<(&'a [u8], Option<Vec<u8>>)> {
        let mut prefix = import;
        loop {
            if let Some(root) = self.roots.get(prefix) {
                let root = (*root)?;
                let dir = if prefix == import { root.to_vec() } else { packages::join(root, &import.as_bytes()[prefix.len() + 1..]) };
                let package = (self.owners.get(dir.as_slice()) == Some(&root)).then_some(dir);
                return Some((root, package));
            }
            prefix = prefix.rsplit_once('/')?.0;
        }
    }
}

/// `//go:build ignore` (or the old `// +build ignore`) before the package clause.
pub(super) fn build_ignored(source: &str) -> bool {
    for line in source.lines() {
        let line = line.trim();
        if line.starts_with("package ") || line == "package" {
            return false;
        }
        let expression = line.strip_prefix("//go:build").or_else(|| line.strip_prefix("// +build"));
        if let Some(rest) = expression
            && rest.starts_with(char::is_whitespace)
            && rest.split(|c: char| c.is_whitespace() || c == ',').find(|w| !w.is_empty()) == Some("ignore")
        {
            return true;
        }
    }
    false
}

/// Tokens, each with whether a line break came before it.
fn lex(source: &str) -> Vec<(Token<'_>, bool)> {
    let mut chars = source.char_indices().peekable();
    let mut out = Vec::new();
    let mut line = true;
    while let Some((start, x)) = chars.next() {
        if x == '\n' {
            line = true;
            continue;
        }
        if x.is_whitespace() {
            continue;
        }
        let token = if x == '/' && chars.next_if(|&(_, c)| c == '/').is_some() {
            while chars.next_if(|&(_, c)| c != '\n').is_some() {}
            continue;
        } else if x == '/' && chars.next_if(|&(_, c)| c == '*').is_some() {
            while let Some((_, c)) = chars.next() {
                line |= c == '\n';
                if c == '*' && chars.next_if(|&(_, c)| c == '/').is_some() { break; }
            }
            continue;
        } else if matches!(x, '"' | '\'' | '`') {
            let mut value = Token::Value;
            while let Some((end, c)) = chars.next_if(|&(_, c)| x == '`' || c != '\n') {
                if c == x {
                    if x != '\'' { value = Token::Str(&source[start + 1..end], x); }
                    break;
                }
                if c == '\\' && x != '`' { chars.next_if(|&(_, c)| c != '\n'); }
            }
            value
        } else if ident_start(x) {
            while chars.next_if(|&(_, c)| ident_part(c)).is_some() {}
            let end = chars.peek().map_or(source.len(), |&(i, _)| i);
            Token::Ident(source[start..end].to_owned())
        } else if x.is_ascii_digit() {
            while chars.next_if(|&(_, c)| ident_part(c) || c == '.').is_some() {}
            Token::Value
        } else {
            Token::Punct(x)
        };
        out.push((token, line));
        line = false;
    }
    out
}

/// Decode only import literals. Keep their original spelling separately for the highlight.
fn import_path(written: &str, quote: char) -> Option<String> {
    let path = if quote == '`' {
        written.replace('\r', "")
    } else if !written.contains('\\') {
        written.to_owned()
    } else {
        let mut bytes = Vec::with_capacity(written.len());
        let mut chars = written.chars();
        let mut buf = [0; 4];
        while let Some(c) = chars.next() {
            if c != '\\' {
                bytes.extend_from_slice(c.encode_utf8(&mut buf).as_bytes());
                continue;
            }
            let (digits, radix, mut value, unicode) = match chars.next()? {
                'x' => (2, 16, 0, false),
                'u' => (4, 16, 0, true),
                'U' => (8, 16, 0, true),
                c @ '0'..='7' => (2, 8, c.to_digit(8)?, false),
                _ => return None, // All named escapes produce characters forbidden in import paths.
            };
            for _ in 0..digits { value = value * radix + chars.next()?.to_digit(radix)?; }
            if unicode {
                bytes.extend_from_slice(char::from_u32(value)?.encode_utf8(&mut buf).as_bytes());
            } else {
                bytes.push(u8::try_from(value).ok()?);
            }
        }
        String::from_utf8(bytes).ok()?
    };
    const FORBIDDEN: &str = "!\"#$%&'()*,:;<=>?[\\]^`{|}\u{fffd}";
    let invalid = |c: char| c.is_whitespace() || c.is_control() || FORBIDDEN.contains(c);
    (!path.split('/').any(str::is_empty) && !path.contains(invalid)).then_some(path)
}

/// Reads one file.
pub(super) fn read(source: &str) -> Facts {
    let lines = SourceLines::new(source);
    // A byte-order mark is no part of the first line.
    let source = source.strip_prefix('﻿').unwrap_or(source);
    let tokens = lex(source);
    let t: Vec<&Token> = tokens.iter().map(|(t, _)| t).collect();
    let ident = |k: usize| match t.get(k) {
        Some(Token::Ident(x)) => Some(x.as_str()),
        _ => None,
    };
    let punct = |k: usize, p: char| matches!(t.get(k), Some(Token::Punct(x)) if *x == p);
    let mut facts = Facts {
        ignored: build_ignored(source),
        ..Default::default()
    };
    let mut braces = 0usize;
    let mut parens = 0usize;
    let mut k = 0;
    while k < t.len() {
        let top = braces == 0 && parens == 0;
        match t[k] {
            Token::Punct('{') => braces += 1,
            Token::Punct('}') => braces = braces.saturating_sub(1),
            Token::Punct('(') => parens += 1,
            Token::Punct(')') => parens = parens.saturating_sub(1),
            Token::Ident(w) if top && w == "package" && facts.package.is_none() => {
                facts.package = ident(k + 1).map(str::to_owned);
                k += 2;
                continue;
            }
            Token::Ident(w) if top && w == "import" => {
                // import "fmt"; import f "fmt"; import ( … )
                let entry = |j: usize| -> Option<(Import, usize)> {
                    let (alias, literal) = match t.get(j)? {
                        Token::Ident(alias) => (Some(alias.clone()), j + 1),
                        Token::Punct('.') => (Some(".".into()), j + 1),
                        _ => (None, j),
                    };
                    let Token::Str(written, quote) = t.get(literal)? else { return None };
                    Some((Import { path: import_path(written, *quote)?, site: lines.token(written), alias }, literal + 1))
                };
                if punct(k + 1, '(') {
                    let mut j = k + 2;
                    while j < t.len() && !punct(j, ')') {
                        match entry(j) {
                            Some((found, next)) => {
                                facts.imports.push(found);
                                j = next;
                            }
                            None => j += 1,
                        }
                    }
                    k = j + 1;
                } else if let Some((found, next)) = entry(k + 1) {
                    facts.imports.push(found);
                    k = next;
                } else {
                    k += 1;
                }
                continue;
            }
            Token::Ident(w) if top && w == "type" => {
                if punct(k + 1, '(') {
                    // type ( A struct{…}; B = int ): each line's first name.
                    let mut j = k + 2;
                    let mut depth = 0usize;
                    while j < t.len() && !(depth == 0 && punct(j, ')')) {
                        match t[j] {
                            Token::Punct('(' | '{' | '[') => depth += 1,
                            Token::Punct(')' | '}' | ']') => depth = depth.saturating_sub(1),
                            Token::Ident(name) if depth == 0 && tokens[j].1 => facts.outline.push(item(OutlineKind::Type, name)),
                            // A field's type names an import too: `Body io.Reader`.
                            Token::Ident(x) if !punct(j - 1, '.') && punct(j + 1, '.') && facts.selectors.len() < SELECTORS => {
                                if let Some(name) = ident(j + 2) {
                                    facts.selectors.push((x.clone(), name.to_owned()));
                                }
                            }
                            _ => {}
                        }
                        j += 1;
                    }
                    k = j + 1;
                    continue;
                }
                if let Some(name) = ident(k + 1) {
                    facts.outline.push(item(OutlineKind::Type, name));
                }
            }
            Token::Ident(w) if top && w == "func" => {
                if punct(k + 1, '(') {
                    // A method: func (r *T[K]) Name(…), starting its line. Elsewhere `func(` is a
                    // function type (`type H func(*Request)`) or a function literal.
                    let mut j = k + 2;
                    let mut names = Vec::new();
                    let mut square = 0usize;
                    while j < t.len() && !punct(j, ')') {
                        match t[j] {
                            Token::Punct('[') => square += 1,
                            Token::Punct(']') => square = square.saturating_sub(1),
                            Token::Ident(x) if square == 0 => names.push(x.clone()),
                            _ => {}
                        }
                        j += 1;
                    }
                    let method = tokens[k].1 && ident(j + 1).is_some() && (punct(j + 2, '(') || punct(j + 2, '['));
                    if method {
                        // `r *T` or `r T` names the receiver first; `T` and `*T` do not.
                        if let Some(receiver) = names.last() {
                            facts.methods.push(receiver.clone());
                        }
                        k = j;
                        continue;
                    }
                } else if let Some(name) = ident(k + 1) {
                    facts.outline.push(item(OutlineKind::Function, name));
                }
            }
            Token::Ident(x) if !(k > 0 && punct(k - 1, '.')) && punct(k + 1, '.') && facts.selectors.len() < SELECTORS => {
                if let Some(name) = ident(k + 2) {
                    facts.selectors.push((x.clone(), name.to_owned()));
                }
            }
            _ => {}
        }
        k += 1;
    }
    facts
}

fn item(kind: OutlineKind, name: &str) -> OutlineItem {
    OutlineItem {
        kind,
        name: name.as_bytes().to_vec(),
        visibility: Vec::new(),
        exported: exported(name),
        of_trait: None,
        functions: 0,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn import_locations_preserve_spelling_and_skip_invalid_literals() {
        let src = concat!("\u{feff}package p; import (/* 雪 */ a \"app/lib\"; b `app/lib`)\r\n",
            "import \"app/\\x6c\\151\\u0062\"\r\n", "import \"app/\\xC3\\xA9\"\n",
            "import \"app/\\q\"\n", "import \"app/\\uD800\"\n", "import \"app/lib\n",
            "/* import \"app/lib\" */\n", "var docs = `\nimport \"app/lib\"\n`");
        let imports = read(src).imports;
        assert_eq!(imports.len(), 4);
        let first = src.lines().next().unwrap();
        let offsets: Vec<_> = first.match_indices("app/lib").map(|(i, _)| i as u32).collect();
        for (import, start) in imports.iter().zip(offsets) {
            assert_eq!(import.path, "app/lib");
            assert_eq!(import.site, SourceLocation { line: 1, columns: (start, start + 7) });
        }
        for (i, path, written) in [(2, "app/lib", r"app/\x6c\151\u0062"), (3, "app/é", r"app/\xC3\xA9")] {
            let import = &imports[i];
            let line = src.lines().nth(import.site.line as usize - 1).unwrap();
            let (start, end) = import.site.columns;
            assert_eq!((import.path.as_str(), &line[start as usize..end as usize]), (path, written));
        }
    }

    #[test]
    fn package_imports_selectors_and_build_ignore() {
        let facts = read(
            "// Copyright\n\n// Package http serves.\npackage http\n\nimport (\n\t\"bufio\"\n\tnetpkg \"net\"\n\t_ \"embed\"\n\t. \"strings\"\n\t\"math/rand/v2\"\n)\n\nimport \"fmt\"\n\nvar s = \"io.Reader in a string\" // io.Writer in a comment\nfunc Get(url string) (*Response, error) { r := bufio.NewReader(nil); netpkg.Dial(); fmt.Println(r.x.Y); return nil, rand.IntN }\n",
        );
        assert_eq!(facts.package.as_deref(), Some("http"));
        assert!(!facts.ignored);
        let paths: Vec<(&str, Option<&str>)> = facts.imports.iter().map(|i| (i.path.as_str(), i.alias.as_deref())).collect();
        assert_eq!(paths, [("bufio", None), ("net", Some("netpkg")), ("embed", Some("_")), ("strings", Some(".")), ("math/rand/v2", None), ("fmt", None)]);
        let used: Vec<(&str, &str)> = facts.selectors.iter().map(|(a, b)| (a.as_str(), b.as_str())).collect();
        assert_eq!(used, [("bufio", "NewReader"), ("netpkg", "Dial"), ("fmt", "Println"), ("r", "x"), ("rand", "IntN")]);
        assert!(read("//go:build ignore\n\npackage main\n").ignored);
        assert!(read("// +build ignore\n\npackage main\n").ignored);
        assert!(!read("//go:build linux && !ignore\npackage main\n").ignored);
        assert!(!read("package main\n//go:build ignore\n").ignored);
    }

    #[test]
    fn types_functions_and_methods_at_the_top_level() {
        let facts = read(
            "package p\n\ntype Client struct { Timeout int }\ntype (\n\tHeader map[string][]string\n\tcookie struct{ a, b int }\n\tAlias = int\n)\n\nfunc Get() {}\nfunc (c *Client) Do() {}\nfunc (c Client) do() {}\nfunc (Client) Close() {}\nfunc (s *Set[T]) Add(v T) {}\nfunc Map[T any](f func(T) T) {}\nfunc init() { type local struct{}; func() {}() }\ntype HandlerFunc func(ResponseWriter, *Request)\nfunc Serve() {}\nvar f = func(r io.Reader) error { return nil }\ntype (\n\tBody struct{ R io.Reader }\n)\n",
        );
        let rows: Vec<(OutlineKind, String, bool)> = facts.outline.iter().map(|o| (o.kind, String::from_utf8(o.name.clone()).unwrap(), o.exported)).collect();
        assert_eq!(
            rows,
            [
                (OutlineKind::Type, "Client".into(), true),
                (OutlineKind::Type, "Header".into(), true),
                (OutlineKind::Type, "cookie".into(), false),
                (OutlineKind::Type, "Alias".into(), true),
                (OutlineKind::Function, "Get".into(), true),
                (OutlineKind::Function, "Map".into(), true),
                (OutlineKind::Function, "init".into(), false),
                (OutlineKind::Type, "HandlerFunc".into(), true),
                (OutlineKind::Function, "Serve".into(), true),
                (OutlineKind::Type, "Body".into(), true),
            ]
        );
        // A function type and a function literal are no methods.
        assert_eq!(facts.methods, ["Client", "Client", "Client", "Set"]);
        assert_eq!(facts.selectors.iter().filter(|(a, b)| a == "io" && b == "Reader").count(), 2);
    }
}
