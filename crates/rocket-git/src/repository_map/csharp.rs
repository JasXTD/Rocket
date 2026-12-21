//! A small lexical reader for C#: the namespaces a file declares, its using directives,
//! the names it uses, and the types each namespace declares (classes, structs,
//! interfaces, enums, records and delegates), each with its own methods counted.
//! Comments, strings, verbatim and raw strings are skipped; an interpolated string's
//! holes are read as code. Preprocessor lines are skipped and only an `#if`'s first
//! branch is read, so that braces split across branches count once.
use super::{AssetReferences, ModuleLanguage, OutlineItem, OutlineKind, packages};
use super::references::{QualifiedName, SourceLines, SourceLocation, byte_offsets};
use crate::{CancellationToken, Result};
use std::{collections::{BTreeMap, BTreeSet}, ops::Range, sync::Arc};

#[derive(Clone, Debug, PartialEq, Eq)]
enum Token {
    Ident(String),
    /// A string, a character or a number.
    Value,
    Punct(char),
}

/// What one file declares and uses.
#[derive(Clone, Debug, Default)]
pub(super) struct Facts {
    /// The file's namespace: the file-scoped one, else the first it opens; empty for
    /// the global namespace.
    pub namespace: Vec<String>,
    /// Includes secondary namespace blocks, even when their only content is a directive.
    pub namespaces: BTreeSet<String>,
    types: Vec<TypeDecl>,
    pub usings: Vec<Using>,
    /// The names the file uses outside its namespace and using lines.
    pub names: BTreeSet<String>,
    /// Dotted names that may start with a namespace (`Acme.Store.Db`), as their parts.
    pub qualified: Vec<QualifiedUse>,
    /// The types declared in a namespace, each with that namespace, in order.
    pub outline: Vec<(Vec<String>, OutlineItem)>,
}
#[derive(Clone, Debug)]
pub(super) struct QualifiedUse {
    pub name: QualifiedName,
    pub scope: Arc<[String]>,
    absolute: bool,
    /// Generic arity of the last part before the dotted expression ends.
    arity: Option<usize>,
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Using {
    /// The namespace or type it names, without generic arguments.
    pub path: Vec<String>,
    /// `using static Acme.Util.Strings;`: a type's members.
    pub members: bool,
    /// `using Db = Acme.Store.Database;`: the alias.
    pub alias: Option<String>,
    /// `global using …;`: it holds for every file of the project.
    pub global: bool,
    /// The namespace enclosing the directive itself. Empty for a compilation-unit directive.
    pub scope: Vec<String>,
    absolute: bool,
    /// Each type name includes its generic arity, as in CLR metadata.
    key: String,
    type_only: bool,
    pub site: SourceLocation,
}

#[derive(Clone, Debug)]
struct TypeDecl {
    namespace: String,
    key: String,
    partial: bool,
    file_local: bool,
}

const QUALIFIED: usize = 20_000;
const OUTLINE: usize = 4096;
const NAMES: usize = 100_000;
/// How far a declaration's words are looked through, and a parameter list: past these
/// a run of tokens is no declaration, and an unfinished one costs no more.
const LOOK: usize = 256;
const PARAMETERS: usize = 4096;
const MODIFIERS: &[&str] = &[
    "public", "internal", "private", "protected", "file", "static", "sealed", "abstract", "partial", "readonly", "ref", "unsafe", "new",
    "extern",
];
const ACCESS: &[&str] = &["public", "internal", "protected", "private", "file"];
/// Words that can stand before a method's name in a type's body yet are no type.
const NOT_TYPES: &[&str] = &["new", "return", "throw", "else", "case", "await", "yield", "is", "as", "in", "out", "this", "base", "nameof", "typeof", "sizeof", "default"];

fn ident_start(c: char) -> bool {
    c == '_' || c.is_alphabetic()
}
fn ident_part(c: char) -> bool {
    c == '_' || c.is_alphanumeric()
}

/// A string being read: verbatim (`@"…"`), raw with its quote count, and the `$`
/// count of an interpolated one (0 when it is not).
#[derive(Clone, Copy, Debug)]
struct Text {
    verbatim: bool,
    quotes: usize,
    dollars: usize,
}
/// Reads a string's text from `c[i]`: where it stops, after its end or after the
/// braces that open a hole.
fn text_rest(c: &[char], mut i: usize, s: Text) -> (usize, bool) {
    while i < c.len() {
        let x = c[i];
        if s.quotes >= 3 {
            if x == '"' && c[i..].iter().take_while(|q| **q == '"').count() >= s.quotes {
                return (i + c[i..].iter().take_while(|q| **q == '"').count(), false);
            }
            if x == '{' && s.dollars > 0 {
                let run = c[i..].iter().take_while(|q| **q == '{').count();
                if run >= s.dollars {
                    return (i + run, true);
                }
                i += run;
                continue;
            }
            i += 1;
            continue;
        }
        match x {
            '"' if s.verbatim && c.get(i + 1) == Some(&'"') => i += 2,
            '"' => return (i + 1, false),
            '\\' if !s.verbatim => i += 2,
            '\n' if !s.verbatim => return (i, false),
            '{' if s.dollars > 0 && c.get(i + 1) == Some(&'{') => i += 2,
            '{' if s.dollars > 0 => return (i + 1, true),
            _ => i += 1,
        }
    }
    (c.len(), false)
}

#[derive(Clone, Copy)]
struct Branch {
    taken: bool,
    followed: bool,
}

fn lex(source: &str) -> (Vec<Token>, Vec<Range<usize>>) {
    let c: Vec<char> = source.chars().collect();
    let mut out = Vec::new();
    let mut spans = Vec::new();
    let mut byte_offset = byte_offsets(&c);
    // Holes of interpolated strings being read as code: their string, and the braces
    // opened inside so far.
    let mut holes: Vec<(Text, usize)> = Vec::new();
    let mut text: Option<Text> = None;
    let mut branches: Vec<Branch> = Vec::new();
    let mut start = true;
    let mut i = usize::from(c.first() == Some(&'\u{feff}'));
    while i < c.len() {
        if let Some(s) = text.take() {
            let (end, hole) = text_rest(&c, i, s);
            if hole {
                holes.push((s, 0));
            }
            i = end;
            continue;
        }
        let x = c[i];
        if x == '\n' {
            start = true;
            i += 1;
            continue;
        }
        if x.is_whitespace() {
            i += 1;
            continue;
        }
        if x == '/' && c.get(i + 1) == Some(&'/') {
            while i < c.len() && c[i] != '\n' {
                i += 1;
            }
            continue;
        }
        if x == '/' && c.get(i + 1) == Some(&'*') {
            i += 2;
            while i < c.len() && !(c[i] == '*' && c.get(i + 1) == Some(&'/')) {
                i += 1;
            }
            i = (i + 2).min(c.len());
            continue;
        }
        if x == '#' && start && holes.is_empty() {
            let mut j = i + 1;
            while j < c.len() && c[j] != '\n' {
                j += 1;
            }
            let line: String = c[i + 1..j].iter().collect();
            // `#if false // for now`: the comment is no part of the condition.
            let line = line.split("//").next().unwrap_or_default();
            let mut words = line.split_whitespace();
            let name = words.next().unwrap_or_default();
            let rest: Vec<&str> = words.collect();
            let value = match rest.as_slice() {
                ["false"] | ["0"] => Some(false),
                ["true"] | ["1"] => Some(true),
                _ => None,
            };
            match name {
                "if" => branches.push(Branch { taken: value != Some(false), followed: value != Some(false) }),
                "elif" | "else" => {
                    if let Some(b) = branches.last_mut() {
                        b.taken = !b.followed && value != Some(false);
                        b.followed |= b.taken;
                    }
                }
                "endif" => {
                    branches.pop();
                }
                _ => {}
            }
            i = j;
            continue;
        }
        start = false;
        let reading = branches.iter().all(|b| b.taken);
        // Strings: "…", @"…", $"…", $@"…", @$"…", """…""" and $$"""…""".
        let mut j = i;
        let mut dollars = 0;
        let mut verbatim = false;
        while matches!(c.get(j), Some('$' | '@')) {
            if c[j] == '$' {
                dollars += 1;
            } else {
                verbatim = true;
            }
            j += 1;
        }
        let begin = i;
        let token = if c.get(j) == Some(&'"') && (j > i || x == '"') {
            // A verbatim string has no raw form: `@"""a"""` holds `"a"`.
            let quotes = if verbatim { 1 } else { c[j..].iter().take_while(|q| **q == '"').count() };
            let s = if quotes >= 3 {
                Text { verbatim: false, quotes, dollars }
            } else {
                Text { verbatim, quotes: 1, dollars }
            };
            // `""` is an empty string, not the start of a raw one.
            i = j + if quotes >= 3 { quotes } else { 1 };
            if quotes == 2 {
                i = j + 2;
            } else {
                text = Some(s);
            }
            Token::Value
        } else if x == '\'' {
            let mut j = i + 1;
            while j < c.len() && c[j] != '\'' && c[j] != '\n' {
                j += if c[j] == '\\' { 2 } else { 1 };
            }
            i = if c.get(j) == Some(&'\'') { j + 1 } else { j.min(c.len()) };
            Token::Value
        } else if x == '@' && c.get(i + 1).is_some_and(|n| ident_start(*n)) {
            // @class: a verbatim name.
            let begin = i + 1;
            i += 1;
            while i < c.len() && ident_part(c[i]) {
                i += 1;
            }
            Token::Ident(c[begin..i].iter().collect())
        } else if ident_start(x) {
            let begin = i;
            while i < c.len() && ident_part(c[i]) {
                i += 1;
            }
            Token::Ident(c[begin..i].iter().collect())
        } else if x.is_ascii_digit() {
            while i < c.len() && (c[i].is_alphanumeric() || c[i] == '_' || c[i] == '.' && c.get(i + 1).is_some_and(char::is_ascii_digit)) {
                i += 1;
            }
            Token::Value
        } else {
            i += 1;
            match x {
                '{' => {
                    if let Some(h) = holes.last_mut() {
                        h.1 += 1;
                    }
                }
                '}' => match holes.last_mut() {
                    Some((s, 0)) => {
                        text = Some(*s);
                        holes.pop();
                        continue;
                    }
                    Some(h) => h.1 -= 1,
                    None => {}
                },
                _ => {}
            }
            Token::Punct(x)
        };
        if reading {
            out.push(token);
            spans.push(byte_offset(begin)..byte_offset(i));
        }
    }
    (out, spans)
}

#[derive(Clone, Debug, PartialEq, Eq)]
enum Scope {
    Namespace(Vec<String>),
    /// A type declared in a namespace, by outline index and name.
    Type { outline: Option<usize>, name: String, key: Option<String>, file_local: bool },
    Other,
}

/// The namespace being read: the file-scoped one, then each block's.
fn current(file: &[String], scopes: &[Scope]) -> Vec<String> {
    let mut n = file.to_vec();
    for s in scopes {
        if let Scope::Namespace(parts) = s {
            n.extend(parts.iter().cloned());
        }
    }
    n
}

fn type_key(name: &str, arity: usize) -> String {
    if arity == 0 { name.to_owned() } else { format!("{name}`{arity}") }
}

/// The arity of a balanced generic list. Commas inside tuples, arrays or nested
/// generics belong to those types.
fn generic_args(t: &[Token], at: usize) -> Option<(usize, usize)> {
    if t.get(at) != Some(&Token::Punct('<')) { return None; }
    let (mut depth, mut grouped, mut arity) = (1, 0usize, 1);
    for (i, token) in t.iter().enumerate().skip(at + 1).take(PARAMETERS) {
        match token {
            Token::Punct('<') => depth += 1,
            Token::Punct('>') => {
                depth -= 1;
                if depth == 0 { return (grouped == 0 && i > at + 1).then_some((arity, i + 1)); }
            }
            Token::Punct('(' | '[') => grouped += 1,
            Token::Punct(')' | ']') => grouped = grouped.checked_sub(1)?,
            Token::Punct(',') if depth == 1 && grouped == 0 => arity += 1,
            Token::Punct(';' | '{' | '}') | Token::Value => return None,
            _ => {}
        }
    }
    None
}

/// Read a single named namespace or type. Compound aliases with several target
/// types have no single declaration to navigate to.
fn using_name(t: &[Token], mut i: usize, allow_type: bool) -> Option<(Vec<String>, String, bool, usize)> {
    let mut path = Vec::new();
    let mut key = String::new();
    let mut type_only = false;
    loop {
        let Token::Ident(name) = t.get(i)? else { return None };
        path.push(name.clone());
        i += 1;
        let mut arity = 0;
        if allow_type && t.get(i) == Some(&Token::Punct('<')) {
            (arity, i) = generic_args(t, i)?;
            type_only = true;
        }
        if !key.is_empty() { key.push('.'); }
        if arity == 0 { key.push_str(name); } else { key.push_str(&type_key(name, arity)); }
        if t.get(i) != Some(&Token::Punct('.')) { break; }
        i += 1;
    }
    if allow_type {
        loop {
            match t.get(i) {
                Some(Token::Punct('?' | '*')) => i += 1,
                Some(Token::Punct('[')) => {
                    i += 1;
                    while t.get(i) == Some(&Token::Punct(',')) { i += 1; }
                    if t.get(i) != Some(&Token::Punct(']')) { return None; }
                    i += 1;
                }
                _ => break,
            }
            type_only = true;
        }
    }
    Some((path, key, type_only, i))
}

/// Reads one file.
pub(super) fn read(source: &str) -> Facts {
    let (t, spans) = lex(source);
    let lines = SourceLines::new(source);
    let ident = |k: usize| match t.get(k) {
        Some(Token::Ident(x)) => Some(x.as_str()),
        _ => None,
    };
    let punct = |k: usize, p: char| matches!(t.get(k), Some(Token::Punct(x)) if *x == p);
    let keyword = |k: usize, word: &str| spans.get(k).is_some_and(|span| &source[span.clone()] == word);
    // A dotted name from `k` (`global::` left out), its parts and where it ends.
    let dotted = |mut k: usize| -> (Vec<String>, usize) {
        if keyword(k, "global") && punct(k + 1, ':') && punct(k + 2, ':') {
            k += 3;
        }
        let mut parts = Vec::new();
        while let Some(part) = ident(k) {
            parts.push(part.to_owned());
            k += 1;
            if !punct(k, '.') || ident(k + 1).is_none() {
                break;
            }
            k += 1;
        }
        (parts, k)
    };
    let mut facts = Facts::default();
    let mut scopes: Vec<Scope> = Vec::new();
    // `namespace Acme.Store;` holds for the whole file.
    let mut file_namespace: Vec<String> = Vec::new();
    let mut qualified_scope: Option<Arc<[String]>> = None;
    // The file's namespace: its first type's, else the first one it names.
    let mut first_type: Option<Vec<String>> = None;
    let mut first_named: Option<Vec<String>> = None;
    let mut modifiers: Vec<String> = Vec::new();
    let mut next_scope: Option<Scope> = None;
    let mut assigned = false;
    let (mut parens, mut squares) = (0usize, 0usize);
    let mut k = 0;
    while k < t.len() {
        let level = scopes.iter().all(|s| matches!(s, Scope::Namespace(_))) && parens == 0 && squares == 0;
        let type_level = level || scopes.len() < LOOK && parens == 0 && squares == 0 && matches!(scopes.last(), Some(Scope::Type { .. }));
        let body = match scopes.last() {
            Some(Scope::Type { outline: Some(at), name, .. }) if parens == 0 && squares == 0 => Some((*at, name.clone())),
            _ => None,
        };
        match &t[k] {
            Token::Punct('{') => {
                scopes.push(next_scope.take().unwrap_or(Scope::Other));
                modifiers.clear();
                assigned = false;
            }
            Token::Punct('}') => {
                if matches!(scopes.pop(), Some(Scope::Namespace(_))) { qualified_scope = None; }
                modifiers.clear();
                assigned = false;
            }
            Token::Punct('(') => parens += 1,
            Token::Punct(')') => parens = parens.saturating_sub(1),
            Token::Punct('[') => squares += 1,
            Token::Punct(']') => squares = squares.saturating_sub(1),
            Token::Punct(';') => {
                modifiers.clear();
                next_scope = None;
                assigned = false;
            }
            Token::Punct('=') if body.is_some() => assigned = true,
            Token::Ident(_) if level && keyword(k, "namespace") => {
                qualified_scope = None;
                let (parts, end) = dotted(k + 1);
                if punct(end, ';') {
                    file_namespace = parts;
                    first_named.get_or_insert_with(|| current(&file_namespace, &scopes));
                    facts.namespaces.insert(file_namespace.join("."));
                } else if punct(end, '{') {
                    let mut full = current(&file_namespace, &scopes);
                    full.extend(parts.iter().cloned());
                    facts.namespaces.insert(full.join("."));
                    first_named.get_or_insert(full);
                    next_scope = Some(Scope::Namespace(parts));
                }
                k = end;
                continue;
            }
            Token::Ident(_) if level && (keyword(k, "using") || keyword(k, "global") && keyword(k + 1, "using")) => {
                let global = keyword(k, "global");
                let mut j = if global { k + 2 } else { k + 1 };
                let members = keyword(j, "static");
                j += usize::from(members);
                j += usize::from(keyword(j, "unsafe"));
                let alias = if ident(j).is_some() && punct(j + 1, '=') {
                    let a = ident(j).map(str::to_owned);
                    j += 2;
                    a
                } else {
                    None
                };
                let absolute = keyword(j, "global") && punct(j + 1, ':') && punct(j + 2, ':');
                if let Some((path, key, type_only, end)) = using_name(&t, j + if absolute { 3 } else { 0 }, alias.is_some() || members)
                    && punct(end, ';')
                {
                    let mut last = spans[j].end;
                    for span in &spans[j + 1..end] {
                        if source[last..span.start].contains('\n') { break; }
                        last = span.end;
                    }
                    let site = lines.location(spans[j].start..last);
                    facts.usings.push(Using { path, key, members, alias, global, absolute, type_only, scope: current(&file_namespace, &scopes), site });
                    k = end;
                    continue;
                }
            }
            Token::Ident(w) if type_level && MODIFIERS.contains(&w.as_str()) && keyword(k, w) => modifiers.push(w.clone()),
            // Not a constraint: `where T : class`, `where T : struct, IComparable<T>`.
            Token::Ident(w) if type_level && matches!(w.as_str(), "class" | "struct" | "interface" | "enum" | "record" | "delegate") && keyword(k, w) && !(k > 0 && (punct(k - 1, ':') || punct(k - 1, ','))) => {
                let (kind, mut j) = match w.as_str() {
                    "class" => (OutlineKind::Class, k + 1),
                    "struct" => (OutlineKind::Struct, k + 1),
                    "interface" => (OutlineKind::Interface, k + 1),
                    "enum" => (OutlineKind::Enum, k + 1),
                    // record, record class, record struct
                    "record" if matches!(ident(k + 1), Some("class" | "struct")) => (OutlineKind::Record, k + 2),
                    "record" => (OutlineKind::Record, k + 1),
                    _ => (OutlineKind::Type, k + 1),
                };
                let name = if kind == OutlineKind::Type {
                    // delegate ReturnType Name(…): the name is the last word before `(`.
                    let mut name = None;
                    let limit = (j + LOOK).min(t.len());
                    while j < limit && !punct(j, '(') && !punct(j, ';') {
                        if let Some(x) = ident(j) {
                            name = Some((x.to_owned(), j));
                        }
                        if punct(j, '<') {
                            // Generic arguments: Func<int, bool> Name, or Name<T>(…).
                            let mut depth = 0usize;
                            while j < limit {
                                if punct(j, '<') {
                                    depth += 1;
                                } else if punct(j, '>') {
                                    depth -= 1;
                                    if depth == 0 {
                                        break;
                                    }
                                }
                                j += 1;
                            }
                        }
                        j += 1;
                    }
                    name
                } else {
                    ident(j).map(|name| (name.to_owned(), j))
                };
                if let Some((name, name_at)) = name {
                    let namespace = current(&file_namespace, &scopes);
                    let segment = type_key(&name, generic_args(&t, name_at + 1).map_or(0, |(arity, _)| arity));
                    let mut file_local = modifiers.iter().any(|m| m == "file");
                    let key = match scopes.last() {
                        Some(Scope::Type { key: outer, file_local: local, .. }) => {
                            file_local |= local;
                            outer.as_ref().filter(|o| o.len() + 1 + segment.len() <= super::LABEL_BYTES).map(|o| qualified(o, &segment))
                        }
                        _ => (segment.len() <= super::LABEL_BYTES).then_some(segment),
                    };
                    facts.namespaces.insert(namespace.join("."));
                    if facts.types.len() < OUTLINE && let Some(key) = &key {
                        facts.types.push(TypeDecl { namespace: namespace.join("."), key: key.clone(), partial: modifiers.iter().any(|m| m == "partial"), file_local });
                    }
                    let mut outline = None;
                    if level && facts.outline.len() < OUTLINE {
                        first_type.get_or_insert_with(|| namespace.clone());
                        let visibility = modifiers.iter().find(|m| ACCESS.contains(&m.as_str())).cloned().unwrap_or_default();
                        let exported = visibility != "private" && visibility != "file";
                        facts.outline.push((
                            namespace,
                            OutlineItem {
                                kind,
                                name: name.as_bytes().to_vec(),
                                visibility: visibility.into_bytes(),
                                exported,
                                of_trait: None,
                                functions: 0,
                            },
                        ));
                        outline = Some(facts.outline.len() - 1);
                    }
                    if kind != OutlineKind::Type { next_scope = Some(Scope::Type { outline, name, key, file_local }); }
                    // On past the name (a delegate's parameters next): `record struct` is one type.
                    modifiers.clear();
                    k = if kind == OutlineKind::Type { j } else { j + 1 };
                    continue;
                }
                modifiers.clear();
            }
            Token::Ident(w) if body.is_some() && !assigned && (punct(k + 1, '(') || punct(k + 1, '<')) => {
                // A method: `Type Name(…)` or `Type Name<T>(…)`, then a body, `=>`, `;`,
                // `where` or a constructor's `: base(…)`; or the constructor, named as its type.
                let mut open = k + 1;
                if punct(open, '<') {
                    let mut depth = 0usize;
                    let limit = (open + LOOK).min(t.len());
                    while open < limit {
                        if punct(open, '<') {
                            depth += 1;
                        } else if punct(open, '>') {
                            depth -= 1;
                            if depth == 0 {
                                break;
                            }
                        } else if !matches!(t[open], Token::Ident(_) | Token::Punct(',' | '.' | '?' | '[' | ']')) {
                            break;
                        }
                        open += 1;
                    }
                    open += 1;
                }
                if punct(open, '(') {
                    let (at, name) = body.clone().unwrap_or_default();
                    let prev = k.checked_sub(1).map(|p| &t[p]);
                    let typed = match prev {
                        Some(Token::Ident(p)) => !NOT_TYPES.contains(&p.as_str()),
                        Some(Token::Punct('>' | ']' | '?')) => true,
                        // A tuple: `public (int, int) Get()`.
                        Some(Token::Punct(')')) => tuple_before(&t, k - 1),
                        _ => false,
                    };
                    let created = matches!(prev, Some(Token::Punct('.'))) || matches!(prev, Some(Token::Ident(p)) if p == "new");
                    let constructor = *w == name && !created;
                    if (typed || constructor)
                        && let Some(close) = matching(&t, open)
                    {
                        let ends = punct(close + 1, '{') || punct(close + 1, ';') || punct(close + 1, ':') || punct(close + 1, '=') && punct(close + 2, '>') || ident(close + 1) == Some("where");
                        if ends {
                            facts.outline[at].1.functions += 1;
                        }
                    }
                }
            }
            _ => {}
        }
        if let Token::Ident(w) = &t[k] {
            if facts.names.len() < NAMES && !facts.names.contains(w.as_str()) {
                facts.names.insert(w.clone());
            }
            let starts = !(k > 0 && punct(k - 1, '.')) && punct(k + 1, '.') && ident(k + 2).is_some();
            if starts && facts.qualified.len() < QUALIFIED {
                let alias = k >= 3 && punct(k - 1, ':') && punct(k - 2, ':');
                if !alias || keyword(k - 3, "global") {
                    let (parts, end) = dotted(k);
                    let first = if alias { spans[k - 3].start } else { spans[k].start };
                    let sites = (k..end).step_by(2).map(|j| {
                        let start = if j == k { first } else { spans[j].start };
                        lines.location(start..spans[j].end)
                    });
                    let arity = if punct(end, '<') { generic_args(&t, end).map(|(n, _)| n) } else { Some(0) };
                    let scope = qualified_scope.get_or_insert_with(|| current(&file_namespace, &scopes).into()).clone();
                    facts.qualified.push(QualifiedUse { name: QualifiedName::new(parts, sites), scope, absolute: alias, arity });
                }
            }
        }
        k += 1;
    }
    facts.namespace = first_type.or(first_named).unwrap_or_default();
    facts.namespaces.insert(facts.namespace.join("."));
    facts
}

type Layout = BTreeMap<String, (Vec<u8>, usize, usize)>;

/// One fully qualified name can occur in different projects or be file-local.
struct Symbol {
    project: Arc<[u8]>,
    namespace: Arc<str>,
    folder: Arc<[u8]>,
    owner: Owner,
    file_local: bool,
}

impl Symbol {
    fn visible_in(&self, file: &[u8]) -> bool {
        !self.file_local || matches!(&self.owner, Owner::Type(path) if path.as_ref() == file)
    }

    fn target(&self) -> Option<(packages::ImportTarget<'_>, bool)> {
        let path = match &self.owner {
            Owner::Namespace | Owner::Partial => self.folder.as_ref(),
            Owner::Type(path) => path.as_ref(),
            Owner::Ambiguous => return None,
        };
        let target = packages::ImportTarget { project: &self.project, name: &self.namespace, folder: &self.folder, path };
        Some((target, !matches!(self.owner, Owner::Namespace)))
    }
}

enum Owner {
    Namespace,
    Type(Arc<[u8]>),
    /// All parts name the same logical type, but several files declare it.
    Partial,
    Ambiguous,
}

#[derive(Default)]
pub(super) struct Index {
    symbols: BTreeMap<String, Vec<Symbol>>,
    namespace_names: BTreeSet<String>,
    pub files: BTreeMap<Vec<u8>, Facts>,
    layouts: BTreeMap<Vec<u8>, Layout>,
    roots: Vec<(Vec<u8>, String)>,
    incomplete: bool,
}

/// A type within its namespace, scoped to the declaring file for file-local types.
type TypeKey = (String, Option<Arc<[u8]>>);

#[derive(Default)]
struct Members<'a> {
    primary: Vec<&'a Vec<u8>>,
    secondary: Vec<&'a Vec<u8>>,
    lines: usize,
    /// Unique declaring file and whether every declaration is partial.
    types: BTreeMap<TypeKey, TypeParts>,
}

struct TypeParts {
    file: Option<Arc<[u8]>>,
    partial: bool,
}

fn qualified(namespace: &str, name: &str) -> String {
    if namespace.is_empty() { name.to_owned() } else { format!("{namespace}.{name}") }
}

impl packages::DeclarationIndex for Index {
    const LANGUAGE: ModuleLanguage = ModuleLanguage::CSharp;
    const READ_STEP: &'static str = "read-csharp-declarations";
    fn has_imports(&self) -> bool { self.files.values().any(|f| !f.usings.is_empty()) }
    fn mark_incomplete(&mut self) { self.incomplete = true; }

    fn add_project(&mut self, project: &[u8], files: &[Vec<u8>], texts: &BTreeMap<Vec<u8>, String>, selected: bool, cancel: &CancellationToken) -> Result<()> {
        let mut groups: BTreeMap<String, Members<'_>> = BTreeMap::new();
        for path in files {
            cancel.check()?;
            let Some(source) = texts.get(path) else { continue };
            let facts = read(source);
            let primary = facts.namespace.join(".");
            let file: Arc<[u8]> = Arc::from(path.as_slice());
            for ns in &facts.namespaces {
                let group = groups.entry(ns.clone()).or_default();
                if ns == &primary {
                    group.primary.push(path);
                    group.lines += source.lines().count().max(1);
                } else { group.secondary.push(path); }
                if packages::parent(path).is_empty() { self.roots.push((path.clone(), ns.clone())); }
            }
            for decl in &facts.types {
                let key = (decl.key.clone(), decl.file_local.then(|| file.clone()));
                let parts = groups.get_mut(&decl.namespace).unwrap().types.entry(key)
                    .or_insert_with(|| TypeParts { file: Some(file.clone()), partial: decl.partial });
                if parts.file.as_deref() != Some(path.as_slice()) { parts.file = None; }
                parts.partial &= decl.partial;
            }
            if selected { self.files.insert(path.clone(), facts); }
        }
        let project: Arc<[u8]> = Arc::from(project);
        let mut layout = Layout::new();
        for (ns, group) in groups {
            let members = if group.primary.is_empty() { &group.secondary } else { &group.primary };
            let folder: Arc<[u8]> = Arc::from(packages::main_folder(members.iter().copied()));
            if selected { layout.insert(ns.clone(), (folder.to_vec(), group.primary.len(), group.lines)); }
            let namespace: Arc<str> = Arc::from(ns.as_str());
            let symbol = |owner, file_local| Symbol { project: project.clone(), namespace: namespace.clone(), folder: folder.clone(), owner, file_local };
            for ((name, local), parts) in group.types {
                let owner = match parts.file {
                    Some(file) => Owner::Type(file),
                    None if parts.partial => Owner::Partial,
                    None => Owner::Ambiguous,
                };
                self.symbols.entry(qualified(&ns, &name)).or_default().push(symbol(owner, local.is_some()));
            }
            self.namespace_names.insert(ns.clone());
            self.symbols.entry(ns).or_default().push(symbol(Owner::Namespace, false));
        }
        if selected { self.layouts.insert(project.to_vec(), layout); }
        Ok(())
    }
}

impl Index {
    pub fn layout(&self, project: &[u8]) -> &Layout { &self.layouts[project] }

    pub fn folders(&self) -> impl Iterator<Item = (&str, &[u8])> {
        self.symbols.iter().filter_map(|(name, entries)| {
            let mut namespaces = entries.iter().filter(|s| matches!(s.owner, Owner::Namespace));
            let first = namespaces.next()?;
            namespaces.next().is_none().then_some((name.as_str(), first.folder.as_ref()))
        })
    }

    pub fn root_cards(&self, references: &mut AssetReferences) {
        for (file, ns) in &self.roots { references.root_named_file(file, ModuleLanguage::CSharp, ns); }
    }

    pub fn resolve(&self, project: &[u8], file: &[u8], u: &Using) -> Option<(packages::ImportTarget<'_>, bool)> {
        let scope = if u.absolute { &[] } else { u.scope.as_slice() };
        self.lookup(project, file, scope, &u.key, !u.members && !u.type_only, u.members || u.alias.is_some())
    }

    pub fn qualified_type(&self, project: &[u8], file: &[u8], q: &QualifiedUse, at: usize) -> Option<packages::ImportTarget<'_>> {
        let parts = &q.name.parts;
        let arity = if q.name.ends_at(at) { q.arity? } else { 0 };
        let key = qualified(&parts[..at].join("."), &type_key(&parts[at], arity));
        let scope = if q.absolute { &[] } else { q.scope.as_ref() };
        self.lookup(project, file, scope, &key, false, true).map(|(target, _)| target)
    }

    fn lookup(&self, project: &[u8], file: &[u8], scope: &[String], key: &str, namespaces: bool, types: bool) -> Option<(packages::ImportTarget<'_>, bool)> {
        if scope.len() > LOOK || key.len() > super::LABEL_BYTES { return None; }
        let first = key.split('.').next()?;
        for depth in (0..=scope.len()).rev() {
            let parent = scope[..depth].join(".");
            let full = qualified(&parent, key);
            let candidates = || self.symbols.get(&full).into_iter().flatten().filter(|s| s.visible_in(file) && match s.owner {
                Owner::Namespace => namespaces,
                _ => types,
            });
            if let Some(s) = candidates().find(|s| s.file_local) { return s.target(); }
            let mut own = candidates().filter(|s| s.project.as_ref() == project);
            if let Some(s) = own.next() { return if own.next().is_none() { s.target() } else { None }; }
            let mut siblings = candidates();
            if let Some(s) = siblings.next() { return if !self.incomplete && siblings.next().is_none() { s.target() } else { None }; }
            // Once the first name binds here, a missing member cannot bind in an outer scope.
            let qualifier = qualified(&parent, first);
            let prefix = format!("{qualifier}.");
            if self.symbols.get(&qualifier).is_some_and(|entries| entries.iter().any(|s| s.visible_in(file)))
                || self.namespace_names.range(prefix.clone()..).next().is_some_and(|n| n.starts_with(&prefix)) {
                return None;
            }
        }
        None
    }
}

/// The `)` that closes the `(` at `k`, within a parameter list's reach.
fn matching(t: &[Token], k: usize) -> Option<usize> {
    let mut depth = 0usize;
    for (j, token) in t.iter().enumerate().skip(k).take(PARAMETERS) {
        match token {
            Token::Punct('(') => depth += 1,
            Token::Punct(')') => {
                depth = depth.saturating_sub(1);
                if depth == 0 {
                    return Some(j);
                }
            }
            _ => {}
        }
    }
    None
}

/// Whether the `)` at `close` ends a tuple type, as a member's first word: its `(` stands
/// after a modifier or where a member starts.
fn tuple_before(t: &[Token], close: usize) -> bool {
    let mut depth = 0usize;
    let mut j = close;
    for _ in 0..LOOK {
        match &t[j] {
            Token::Punct(')') => depth += 1,
            Token::Punct('(') => {
                depth -= 1;
                if depth == 0 {
                    return match j.checked_sub(1).map(|p| &t[p]) {
                        None => true,
                        Some(Token::Ident(m)) => MODIFIERS.contains(&m.as_str()) || matches!(m.as_str(), "async" | "virtual" | "override"),
                        Some(Token::Punct('{' | ';' | '}' | ']')) => true,
                        _ => false,
                    };
                }
            }
            _ => {}
        }
        if j == 0 {
            return false;
        }
        j -= 1;
    }
    false
}

#[cfg(test)]
mod tests {
    use super::*;

    fn rows(facts: &Facts) -> Vec<(String, OutlineKind, String, String, bool, usize)> {
        facts
            .outline
            .iter()
            .map(|(n, o)| (n.join("."), o.kind, String::from_utf8(o.name.clone()).unwrap(), String::from_utf8(o.visibility.clone()).unwrap(), o.exported, o.functions))
            .collect()
    }

    #[test]
    fn using_aliases_accept_chained_type_suffixes() {
        let facts = read("using Cells = Grid.Cell?[,][]; using unsafe Ptr = Grid.Cell*; using Grid;");
        let imports: Vec<_> = facts.usings.iter()
            .map(|u| (u.alias.as_deref(), u.key.as_str(), u.type_only))
            .collect();
        assert_eq!(imports, [
            (Some("Cells"), "Grid.Cell", true),
            (Some("Ptr"), "Grid.Cell", true),
            (None, "Grid", false),
        ]);
        assert!(read("using Grid.Cell[];").usings.is_empty());
        assert!(read("using Broken = Grid.Cell[,;").usings.is_empty());
    }

    #[test]
    fn a_file_scoped_namespace_usings_and_types_with_their_methods() {
        let facts = read(
            r#"// using Fake.Namespace;
global using Acme.Shared;
using System;
using static Acme.Util.Strings;
using Db = Acme.Store.Database;
using L = System.Collections.Generic.List<int>;

namespace Acme.Web;

/// <summary>A page.</summary>
[Route("home")]
public sealed partial class HomeController : Controller
{
    private readonly ILogger<HomeController> _log = Create();
    public HomeController(ILogger<HomeController> log) : base(log) { _log = log; }
    public async Task<IActionResult> Index() => View($"Hello {User.Name} and {(x ? "{" : "}")}");
    public T Get<T>(int id) where T : class { return null; }
    protected abstract void Render();
    public string Name { get; set; }
    private class Nested { void Hidden() { } }
    string Text = @"verbatim ""quoted"" class Fake {";
    string Raw = """
        { not code
        """;
#if DEBUG
    void Debug() { }
#else
    void Release() { }
#endif
}
internal record Person(string Name);
public record struct Point(int X, int Y);
file enum Mode { A, B }
public delegate void Handler(object sender, EventArgs e);
interface IRepo { void Save(); Task<int> Count(); }
"#,
        );
        assert_eq!(facts.namespace, ["Acme", "Web"]);
        let usings: Vec<(String, bool, Option<&str>, bool)> = facts.usings.iter().map(|u| (u.path.join("."), u.members, u.alias.as_deref(), u.global)).collect();
        assert_eq!(
            usings,
            [
                ("Acme.Shared".to_owned(), false, None, true),
                ("System".into(), false, None, false),
                ("Acme.Util.Strings".into(), true, None, false),
                ("Acme.Store.Database".into(), false, Some("Db"), false),
                ("System.Collections.Generic.List".into(), false, Some("L"), false),
            ]
        );
        assert_eq!(
            rows(&facts),
            [
                // The constructor, Index, Get, Render and Debug; not Nested's, nor the #else branch.
                ("Acme.Web".to_owned(), OutlineKind::Class, "HomeController".into(), "public".into(), true, 5),
                ("Acme.Web".into(), OutlineKind::Record, "Person".into(), "internal".into(), true, 0),
                ("Acme.Web".into(), OutlineKind::Record, "Point".into(), "public".into(), true, 0),
                ("Acme.Web".into(), OutlineKind::Enum, "Mode".into(), "file".into(), false, 0),
                ("Acme.Web".into(), OutlineKind::Type, "Handler".into(), "public".into(), true, 0),
                ("Acme.Web".into(), OutlineKind::Interface, "IRepo".into(), "".into(), true, 2),
            ]
        );
        assert!(facts.names.contains("User") && facts.names.contains("Controller") && !facts.names.contains("Fake"));
    }

    #[test]
    fn constraints_using_statements_commented_conditions_and_tuples() {
        let facts = read(
            "using var scope = app.Services.CreateScope();\nnamespace Acme.Data;\n\
             public class Cache<TKey, TValue> where TKey : class where TValue : struct\n{\n\
                 public void Put(TKey key, TValue value) { }\n\
                 public (int, int) Size() => (0, 0);\n\
             #if false // not built\n    void Never() { }\n#else\n    void Built() { }\n#endif\n}\n\
             public delegate T Make<T>() where T : class;\n",
        );
        // No type named `where`; `using var` is a statement, not a using line.
        assert_eq!(rows(&facts), [("Acme.Data".to_owned(), OutlineKind::Class, "Cache".into(), "public".into(), true, 3), ("Acme.Data".into(), OutlineKind::Type, "Make".into(), "public".into(), true, 0)]);
        assert!(facts.usings.is_empty());
    }

    #[test]
    fn block_namespaces_nest_and_qualified_names_are_kept() {
        let facts = read(
            "namespace Acme {\n  namespace Store.Sql {\n    class Db { void Open() { var x = global::Acme.Util.Strings.Trim(\"a\"); } }\n  }\n  public class Top { }\n}\nclass Global { }\n",
        );
        assert_eq!(facts.namespace, ["Acme", "Store", "Sql"]);
        let rows: Vec<(String, String)> = facts.outline.iter().map(|(n, o)| (n.join("."), String::from_utf8(o.name.clone()).unwrap())).collect();
        assert_eq!(rows, [("Acme.Store.Sql".to_owned(), "Db".to_owned()), ("Acme".into(), "Top".into()), ("".into(), "Global".into())]);
        assert!(facts.qualified.iter().any(|q| q.name.parts.join(".") == "Acme.Util.Strings.Trim"));
    }
}
