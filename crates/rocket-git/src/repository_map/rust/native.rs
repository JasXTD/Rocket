//! Lexical bindings that can hide an unqualified imported name or foreign function.
use super::{Token, close, macro_group};
use std::{cell::Cell, collections::{HashMap, HashSet}, ops::Range};

fn name(token: &Token) -> Option<&str> {
    match token { Token::Ident(s) | Token::Raw(s) => Some(s), _ => None }
}

/// Token groups are skipped in constant time when finding the end of a pattern,
/// initializer or argument list. Delimiters inside comments and strings were lexed away.
struct Groups<'a> {
    tokens: &'a [Token],
    mate: Vec<usize>,
    remaining: Cell<usize>,
}

impl<'a> Groups<'a> {
    fn new(tokens: &'a [Token]) -> Option<Self> {
        let mut mate = vec![tokens.len(); tokens.len()];
        let mut stack = Vec::new();
        for (i, token) in tokens.iter().enumerate() {
            if close(token).is_some() { stack.push(i); }
            else if let Token::Punct(p @ (")" | "]" | "}")) = token {
                let open = stack.pop()?;
                if close(&tokens[open]) != Some(*p) { return None; }
                mate[open] = i;
                mate[i] = open;
            }
        }
        // Most tokens are visited once in an enclosing header or initializer.
        // Bound repeated lookahead on incomplete or deeply nested source.
        stack.is_empty().then(|| Self { tokens, mate, remaining: Cell::new(tokens.len().saturating_mul(16).saturating_add(1)) })
    }

    fn at(&self, i: usize, p: &str) -> bool { matches!(self.tokens.get(i), Some(Token::Punct(s)) if *s == p) }
    fn end(&self, i: usize) -> usize { self.mate[i].saturating_add(1).min(self.tokens.len()) }
    fn next(&self, i: usize) -> usize { if close(&self.tokens[i]).is_some() { self.end(i) } else { i + 1 } }

    fn step(&self) -> bool {
        let remaining = self.remaining.get();
        self.remaining.set(remaining.saturating_sub(1));
        remaining != 0
    }

    fn until(&self, mut i: usize, end: usize, stop: impl Fn(&Token) -> bool) -> usize {
        while i < end && !stop(&self.tokens[i]) {
            if !self.step() { return end; }
            i = self.next(i);
        }
        i.min(end)
    }

    fn after_generics(&self, start: usize, end: usize) -> usize {
        if !self.at(start, "<") { return start; }
        let mut depth = 1;
        let mut i = start + 1;
        while i < end && self.step() {
            if self.at(i, "<") { depth += 1; }
            if self.at(i, ">") {
                depth -= 1;
                if depth == 0 { return i + 1; }
            }
            i = self.next(i);
        }
        end
    }
}

#[derive(Clone, Copy, PartialEq, Eq)]
pub(super) enum Binding { Free, Local, Pattern }

#[derive(Default)]
pub(super) struct LocalBindings<'a> {
    locals: HashMap<&'a str, Vec<Range<usize>>>,
    patterns: HashMap<&'a str, Vec<Range<usize>>>,
}

impl<'a> LocalBindings<'a> {
    pub(super) fn read(tokens: &'a [Token], glob_uses: bool) -> Option<Self> {
        let mut bindings = Self::default();
        let calls = (!glob_uses).then(|| tokens.windows(2).filter(|p| p[1] == Token::Punct("("))
            .filter_map(|p| name(&p[0])).collect::<HashSet<_>>());
        if calls.as_ref().is_some_and(HashSet::is_empty) { return Some(bindings); }
        let wanted = |n: &str| calls.as_ref().is_none_or(|set| set.contains(n));
        let g = Groups::new(tokens)?;
        let mut braces = Vec::new();
        let mut functions: Vec<Range<usize>> = Vec::new();
        let mut i = 0;
        while i < tokens.len() {
            if g.remaining.get() == 0 { return None; }
            let prev = i.checked_sub(1).and_then(|p| tokens.get(p));
            while functions.last().is_some_and(|f| i >= f.end) { functions.pop(); }
            let scope = braces.last().copied().unwrap_or(0)..braces.last().map_or(tokens.len(), |&open| g.mate[open]);
            // Local value items are visible throughout their block, even before their declaration.
            if functions.last().is_some_and(|f| f.contains(&i))
                && matches!(&tokens[i], Token::Ident(w) if matches!(w.as_str(), "fn" | "const" | "static" | "struct") || glob_uses && super::ITEMS.contains(&w.as_str()))
                && let Some((_, n)) = super::item(tokens, i) && wanted(n)
            {
                bindings.locals.entry(n).or_default().push(scope.clone());
            }
            if glob_uses && let Token::Ident(word) = &tokens[i] {
                let header = if word == "impl" { i + 1 } else { i + 2 };
                if (word == "impl" || matches!(word.as_str(), "fn" | "struct" | "enum" | "union" | "trait" | "type"))
                    && (g.at(header, "<") || word == "enum")
                {
                    let after = g.after_generics(header, scope.end);
                    let body = g.until(after, scope.end, |t| matches!(t, Token::Punct("{" | ";")));
                    let end = if g.at(body, "{") { g.end(body) } else { body };
                    if g.at(header, "<") { bindings.generic_parameters(&g, header, after, end); }
                    if word == "enum" && g.at(body, "{") {
                        // Variant names are declarations. Their fields can still use imported types.
                        let mut variant = body + 1;
                        while variant < g.mate[body] && g.step() {
                            if g.at(variant, "#") && g.at(variant + 1, "[") { variant = g.end(variant + 1); continue; }
                            if let Some(n) = name(&tokens[variant]) { bindings.locals.entry(n).or_default().push(variant..variant + 1); }
                            variant = g.until(variant + 1, g.mate[body], |t| *t == Token::Punct(",")).saturating_add(1);
                        }
                    }
                }
            }
            match &tokens[i] {
                Token::Punct("{") => braces.push(i),
                Token::Punct("}") => { braces.pop(); }
                Token::Punct("#") if g.at(i + 1, "[") || g.at(i + 1, "!") && g.at(i + 2, "[") => {
                    i = g.end(if g.at(i + 1, "[") { i + 1 } else { i + 2 });
                    continue;
                }
                Token::Punct("!") => {
                    if let Some(group) = macro_group(tokens, i) { i = g.end(group); continue; }
                }
                Token::Ident(w) if w == "fn" && tokens.get(i + 1).and_then(name).is_some() => {
                    let args = g.after_generics(i + 2, scope.end);
                    if g.at(args, "(") {
                        let body = g.until(g.end(args), scope.end, |t| matches!(t, Token::Punct("{" | ";")));
                        if g.at(body, "{") {
                            let active = body..g.end(body);
                            functions.push(active.clone());
                            parameters(&g, args + 1..g.mate[args], |r| bindings.pattern(&g, wanted, r, active.clone()));
                        }
                    }
                }
                Token::Ident(w) if w == "let" || w == "for" && !g.at(i + 1, "<")
                    && matches!(prev, None | Some(Token::Punct("{" | "}" | ";" | "(" | "[" | "," | "=" | "=>" | ":"))) => {
                    let end = g.until(i + 1, scope.end, |t| matches!(t, Token::Punct(":" | "=" | ";")) || matches!(t, Token::Ident(s) if s == "in" || s == "let"));
                    if w == "for" && !matches!(tokens.get(end), Some(Token::Ident(s)) if s == "in") { i += 1; continue; }
                    let conditional = w == "for" || matches!(prev, Some(Token::Punct("&&")))
                        || matches!(prev, Some(Token::Ident(s)) if s == "if" || s == "while");
                    if conditional {
                        let guard = g.until(end, scope.end, |t| matches!(t, Token::Punct("&&" | "{" | ";")));
                        let body = g.until(guard, scope.end, |t| matches!(t, Token::Punct("{" | ";")));
                        if g.at(body, "{") { bindings.pattern(&g, wanted, i + 1..end, guard..g.end(body)); }
                    } else {
                        let semi = g.until(end, scope.end, |t| matches!(t, Token::Punct(";")));
                        bindings.pattern(&g, wanted, i + 1..end, semi.saturating_add(1)..scope.end);
                    }
                }
                Token::Punct("|") if matches!(prev, Some(Token::Punct("=" | "(" | "," | "{" | "=>" | ";")))
                    || matches!(prev, Some(Token::Ident(s)) if matches!(s.as_str(), "move" | "async" | "return")) => {
                    let end = g.until(i + 1, scope.end, |t| matches!(t, Token::Punct("|" | ";")));
                    if g.at(end, "|") {
                        let body = end + 1;
                        let active = body..expression_end(&g, body, scope.end);
                        parameters(&g, i + 1..end, |r| bindings.pattern(&g, wanted, r, active.clone()));
                    }
                }
                Token::Punct("=>") => {
                    let mut start = i;
                    while start > scope.start + 1 && !g.at(start - 1, ",") && !g.at(start - 1, "=>") {
                        if !g.step() { return None; }
                        start -= 1;
                        if matches!(tokens[start], Token::Punct(")" | "]" | "}")) { start = g.mate[start].min(start); }
                    }
                    let guard = g.until(start, i, |t| matches!(t, Token::Ident(s) if s == "if"));
                    bindings.pattern(&g, wanted, start..guard, guard..expression_end(&g, i + 1, scope.end));
                }
                _ => {}
            }
            i += 1;
        }
        for ranges in bindings.locals.values_mut().chain(bindings.patterns.values_mut()) {
            ranges.sort_unstable_by_key(|r| r.start);
            ranges.dedup_by(|r, prev| {
                if r.start > prev.end { return false; }
                prev.end = prev.end.max(r.end);
                true
            });
        }
        (g.remaining.get() != 0).then_some(bindings)
    }

    fn generic_parameters(&mut self, g: &Groups<'a>, open: usize, after: usize, item_end: usize) {
        let mut i = open + 1;
        while i < after.saturating_sub(1) && g.step() {
            if g.at(i, "#") && g.at(i + 1, "[") { i = g.end(i + 1); continue; }
            if matches!(&g.tokens[i], Token::Ident(w) if w == "const") { i += 1; }
            if let Some(n) = g.tokens.get(i).and_then(name) { self.locals.entry(n).or_default().push(open..item_end); }
            while i < after && !g.at(i, ",") && g.step() {
                i = if g.at(i, "<") { g.after_generics(i, after) } else { g.next(i) };
            }
            i += 1;
        }
    }

    fn pattern(&mut self, g: &Groups<'a>, wanted: impl Fn(&str) -> bool, range: Range<usize>, active: Range<usize>) {
        let end = range.end;
        for i in range {
            if !g.step() { return; }
            if let Some(n) = name(&g.tokens[i]) && wanted(n)
                && !g.at(i.wrapping_sub(1), "::") && !g.at(i + 1, "::") && !g.at(i + 1, "(") && !g.at(i + 1, "{")
                && (i + 1 == end || !g.at(i + 1, ":"))
            {
                let explicit = g.at(i + 1, "@") || matches!(i.checked_sub(1).and_then(|p| g.tokens.get(p)), Some(Token::Ident(w)) if w == "mut" || w == "ref");
                let ranges = if explicit { &mut self.locals } else { &mut self.patterns };
                let ranges = ranges.entry(n).or_default();
                ranges.push(i..i + 1);
                ranges.push(active.clone());
            }
        }
    }

    pub(super) fn binding(&self, name: &str, position: usize) -> Binding {
        let covers = |ranges: &Vec<Range<usize>>| {
            let i = ranges.partition_point(|r| r.start <= position);
            i != 0 && position < ranges[i - 1].end
        };
        if self.locals.get(name).is_some_and(covers) { Binding::Local }
        else if self.patterns.get(name).is_some_and(covers) { Binding::Pattern }
        else { Binding::Free }
    }
}

fn parameters(g: &Groups<'_>, range: Range<usize>, mut bind: impl FnMut(Range<usize>)) {
    let mut i = range.start;
    while i < range.end {
        let end = g.until(i, range.end, |t| matches!(t, Token::Punct(":" | ",")));
        bind(i..end);
        i = end;
        while i < range.end && !g.at(i, ",") && g.step() {
            i = if g.at(i, "<") { g.after_generics(i, range.end) } else { g.next(i) };
        }
        i += 1;
    }
}

fn expression_end(g: &Groups<'_>, start: usize, end: usize) -> usize {
    if g.at(start, "{") { g.end(start) } else { g.until(start, end, |t| matches!(t, Token::Punct("," | ";" | ")" | "]" | "}"))) }
}

#[cfg(test)]
mod tests {
    use super::super::{ReadBudget, read_for_build};

    #[test]
    fn bare_native_calls_respect_the_lifetime_of_value_bindings() {
        let source = [
            "unsafe extern \"C\" { fn read(); }",
            "fn run() { unsafe {",
            "    let _ptr = read; read();",
            "    { let (read, _) = (make(read()), 0); read(); }",
            "    if let Some(read) = get() && read() { read(); }",
            "    while let Some(read) = get() { read(); }",
            "    for read in callbacks() { read(); }",
            "    match cb { Some(read) if read() => read(), _ => read() }",
            "    callbacks().map(|read: Callback| read());",
            "    { read(); fn read() {} }",
            "    stringify!(read()); let _s = \"read()\";",
            "    read();",
            "} }",
            "fn parameter((read, _): (Callback, ())) { read(); }",
            "impl Device { fn read(&self) { unsafe { read(); } } }",
            "fn generic<F: Fn()>(read: F) { read(); }",
            "fn const_item() { read(); const read: fn() = idle; }",
            "fn field() { let Struct { read: different } = get(); unsafe { read(); } }",
        ].join("\n");
        let facts = read_for_build(&source, &mut ReadBudget::default(), true);
        assert!(!facts.limited);
        let calls: Vec<_> = facts.bare_calls.iter().filter(|c| c.name == "read")
            .map(|c| (c.site.line, c.site.columns.0)).collect();
        let expected: Vec<_> = [(3, 1), (4, 1), (8, 3), (12, 0), (15, 1), (18, 1)].into_iter().map(|(line, occurrence)| {
            let text = source.lines().nth(line - 1).unwrap();
            let column = text.match_indices("read").nth(occurrence).unwrap().0;
            (line as u32, column as u32)
        }).collect();
        assert_eq!(calls, expected);
    }

    #[test]
    fn an_incomplete_or_over_budget_scope_cannot_certify_a_bare_call() {
        let malformed = format!("fn run() {{ {} read(); }}", "x => ".repeat(1000));
        for source in ["fn run() { read();", malformed.as_str()] {
            let facts = read_for_build(source, &mut ReadBudget::default(), true);
            assert!(facts.limited);
            assert!(facts.bare_calls.is_empty());
        }
    }
}
