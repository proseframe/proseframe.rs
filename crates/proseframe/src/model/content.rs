//! Content expressions: which children an inline container may hold, in
//! which order ([`crate::model::InlineSpec::content`]). A port of the
//! inline subset of prosemirror-model's `ContentMatch`
//! (`src/content.ts`).
//!
//! An expression names child **types** and combines them:
//!
//! | syntax | meaning |
//! |---|---|
//! | `a b` | `a`, then `b` |
//! | `a \| b` | `a` or `b` |
//! | `a*`, `a+`, `a?` | any number, one or more, at most one |
//! | `a{2}`, `a{2,4}`, `a{2,}` | exactly two, two to four, two or more |
//! | `(a b)+` | a group of the above |
//!
//! A child type is one of:
//!
//! - `text`: a stretch of text. Text under different marks is still one
//!   stretch, and so is text on both sides of a token a merge left
//!   unpaired: the flat model has no text nodes to count, so `text`
//!   matches the text between two other children however it is
//!   formatted;
//! - `hard-break`: a line break (`\n`) outside a code block;
//! - an inline atom family ([`crate::model::MarkSpec::atomic`]);
//! - an inline container type ([`crate::model::Schema::add_inline`]).
//!
//! A name that is no type names a **group**: every type that declares it
//! ([`crate::model::InlineSpec::group`],
//! [`crate::model::MarkSpec::group`]). `text` and `hard-break` are in the
//! group `inline`, as prosemirror-schema-basic puts them. A type and a
//! group of one name: the name is the type, as in ProseMirror.
//!
//! A footnote whose text is inline is `text*`. A group of references
//! whose members each start with a reference atom is
//! `(text* member)+`, with `member` being `reference text*`: text
//! before a member is the group's, text after one is the member's.
//!
//! # Checked when the type is declared
//!
//! [`crate::model::Schema::add_inline`] refuses an expression that names
//! a type or group the schema does not have yet (the type being declared
//! may name itself, and a group it joins), and one with a **required
//! position only text or types with a required attribute can fill**
//! (`text`, `text+`, `(text | needs-attr)+`): ProseMirror's
//! `checkForDeadEnds`, which keeps the content of every node possible
//! to make from nothing. So a type is declared after the types it names,
//! and two types that hold each other do it through a group they both
//! join.
//!
//! # Departures from ProseMirror
//!
//! - Names may hold `-` (`ref-group`), as this crate's type names do;
//!   ProseMirror's tokenizer splits a name at it.
//! - Only inline types: a block type is no child type here.
//! - Names resolve when matched, not when parsed, so a group a later
//!   declaration joins matches it too. The schema's own check
//!   ([`crate::model::Schema::add_inline`]) is against the schema as it
//!   stands when the type is declared.
//! - There is no filling (`fillBefore`, `createAndFill`): a local edit
//!   whose result the expression refuses is refused
//!   ([`crate::model::inline`], "Content").

use std::fmt;

pub(crate) const TEXT: &str = "text";
pub(crate) const HARD_BREAK: &str = "hard-break";
pub(crate) const INLINE: &str = "inline";

/// A parsed content expression ([module docs](self)).
///
/// Built by [`ContentExpr::parse`], which checks the syntax only; the
/// names are checked against a schema by
/// [`crate::model::Schema::add_inline`] and
/// `Schema::parse_content`, and resolved when matched
/// ([`ContentMatch`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentExpr {
    source: String,
    names: Vec<String>,
    nfa: Vec<Vec<Edge>>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Edge {
    term: Option<usize>,
    to: usize,
}

/// Why an expression could not be parsed ([`ContentExpr::parse`]).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ContentSyntaxError {
    /// The expression.
    pub expr: String,
    /// What is wrong with it, in ProseMirror's words where it has them.
    pub reason: String,
}

impl fmt::Display for ContentSyntaxError {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        write!(f, "{} (in content expression '{}')", self.reason, self.expr)
    }
}

impl std::error::Error for ContentSyntaxError {}

pub(crate) trait ContentTypes {
    fn is_type(&self, name: &str) -> bool;
    fn in_group(&self, name: &str, group: &str) -> bool;
    fn every_type(&self) -> Vec<(String, bool)>;

    fn resolves(&self, term: &str, name: &str) -> bool {
        if self.is_type(term) {
            term == name
        } else {
            self.in_group(name, term)
        }
    }
}

#[derive(Clone, Debug)]
enum Expr {
    Choice(Vec<Expr>),
    Seq(Vec<Expr>),
    Plus(Box<Expr>),
    Star(Box<Expr>),
    Opt(Box<Expr>),
    Range {
        min: usize,
        max: Option<usize>,
        expr: Box<Expr>,
    },
    Name(usize),
}

struct Tokens<'a> {
    source: &'a str,
    tokens: Vec<&'a str>,
    pos: usize,
    names: Vec<String>,
}

fn is_name_char(c: char) -> bool {
    c.is_alphanumeric() || c == '_' || c == '-'
}

impl<'a> Tokens<'a> {
    fn new(source: &'a str) -> Tokens<'a> {
        let mut tokens = Vec::new();
        let mut rest = source;
        while let Some(c) = rest.chars().next() {
            if c.is_whitespace() {
                rest = &rest[c.len_utf8()..];
            } else if is_name_char(c) {
                let end = rest.find(|c| !is_name_char(c)).unwrap_or(rest.len());
                tokens.push(&rest[..end]);
                rest = &rest[end..];
            } else {
                tokens.push(&rest[..c.len_utf8()]);
                rest = &rest[c.len_utf8()..];
            }
        }
        Tokens {
            source,
            tokens,
            pos: 0,
            names: Vec::new(),
        }
    }

    fn next(&self) -> Option<&'a str> {
        self.tokens.get(self.pos).copied()
    }

    fn eat(&mut self, token: &str) -> bool {
        if self.next() == Some(token) {
            self.pos += 1;
            true
        } else {
            false
        }
    }

    fn err<T>(&self, reason: impl Into<String>) -> Result<T, ContentSyntaxError> {
        Err(ContentSyntaxError {
            expr: self.source.to_owned(),
            reason: reason.into(),
        })
    }

    fn name(&mut self, name: &str) -> usize {
        match self.names.iter().position(|n| n == name) {
            Some(k) => k,
            None => {
                self.names.push(name.to_owned());
                self.names.len() - 1
            }
        }
    }
}

fn parse_expr(stream: &mut Tokens<'_>) -> Result<Expr, ContentSyntaxError> {
    let mut exprs = vec![parse_seq(stream)?];
    while stream.eat("|") {
        exprs.push(parse_seq(stream)?);
    }
    Ok(if exprs.len() == 1 {
        exprs.pop().expect("one")
    } else {
        Expr::Choice(exprs)
    })
}

fn parse_seq(stream: &mut Tokens<'_>) -> Result<Expr, ContentSyntaxError> {
    let mut exprs = vec![parse_subscript(stream)?];
    while stream.next().is_some_and(|t| t != ")" && t != "|") {
        exprs.push(parse_subscript(stream)?);
    }
    Ok(if exprs.len() == 1 {
        exprs.pop().expect("one")
    } else {
        Expr::Seq(exprs)
    })
}

fn parse_subscript(stream: &mut Tokens<'_>) -> Result<Expr, ContentSyntaxError> {
    let mut expr = parse_atom(stream)?;
    loop {
        if stream.eat("+") {
            expr = Expr::Plus(Box::new(expr));
        } else if stream.eat("*") {
            expr = Expr::Star(Box::new(expr));
        } else if stream.eat("?") {
            expr = Expr::Opt(Box::new(expr));
        } else if stream.eat("{") {
            expr = parse_range(stream, expr)?;
        } else {
            return Ok(expr);
        }
    }
}

fn parse_num(stream: &mut Tokens<'_>) -> Result<usize, ContentSyntaxError> {
    match stream.next() {
        Some(t) if t.chars().all(|c| c.is_ascii_digit()) => {
            stream.pos += 1;
            t.parse()
                .or_else(|_| stream.err(format!("Number too large: '{t}'")))
        }
        Some(t) => stream.err(format!("Expected number, got '{t}'")),
        None => stream.err("Expected number, got the end of the expression"),
    }
}

fn parse_range(stream: &mut Tokens<'_>, expr: Expr) -> Result<Expr, ContentSyntaxError> {
    let min = parse_num(stream)?;
    let mut max = Some(min);
    if stream.eat(",") {
        max = if stream.next() == Some("}") {
            None
        } else {
            Some(parse_num(stream)?)
        };
    }
    if !stream.eat("}") {
        return stream.err("Unclosed braced range");
    }
    Ok(Expr::Range {
        min,
        max,
        expr: Box::new(expr),
    })
}

fn parse_atom(stream: &mut Tokens<'_>) -> Result<Expr, ContentSyntaxError> {
    if stream.eat("(") {
        let expr = parse_expr(stream)?;
        if !stream.eat(")") {
            return stream.err("Missing closing paren");
        }
        return Ok(expr);
    }
    match stream.next() {
        Some(t) if t.chars().all(is_name_char) => {
            stream.pos += 1;
            Ok(Expr::Name(stream.name(t)))
        }
        Some(t) => stream.err(format!("Unexpected token '{t}'")),
        None => stream.err("Unexpected end of the expression"),
    }
}

struct Builder {
    nfa: Vec<Vec<(Option<usize>, usize)>>,
}

type Loose = Vec<(usize, usize)>;

const LOOSE: usize = usize::MAX;

impl Builder {
    fn node(&mut self) -> usize {
        self.nfa.push(Vec::new());
        self.nfa.len() - 1
    }

    fn edge(&mut self, from: usize, to: usize, term: Option<usize>) -> (usize, usize) {
        self.nfa[from].push((term, to));
        (from, self.nfa[from].len() - 1)
    }

    fn connect(&mut self, edges: &Loose, to: usize) {
        for &(state, k) in edges {
            self.nfa[state][k].1 = to;
        }
    }

    fn compile(&mut self, expr: &Expr, from: usize) -> Loose {
        match expr {
            Expr::Choice(exprs) => exprs.iter().flat_map(|e| self.compile(e, from)).collect(),
            Expr::Seq(exprs) => {
                let mut from = from;
                for (i, e) in exprs.iter().enumerate() {
                    let next = self.compile(e, from);
                    if i == exprs.len() - 1 {
                        return next;
                    }
                    from = self.node();
                    self.connect(&next, from);
                }
                unreachable!("a sequence has at least one part")
            }
            Expr::Star(e) => {
                let looped = self.node();
                self.edge(from, looped, None);
                let inner = self.compile(e, looped);
                self.connect(&inner, looped);
                vec![self.edge(looped, LOOSE, None)]
            }
            Expr::Plus(e) => {
                let looped = self.node();
                let first = self.compile(e, from);
                self.connect(&first, looped);
                let again = self.compile(e, looped);
                self.connect(&again, looped);
                vec![self.edge(looped, LOOSE, None)]
            }
            Expr::Opt(e) => {
                let mut out = vec![self.edge(from, LOOSE, None)];
                out.extend(self.compile(e, from));
                out
            }
            Expr::Range { min, max, expr } => {
                let mut cur = from;
                for _ in 0..*min {
                    let next = self.node();
                    let edges = self.compile(expr, cur);
                    self.connect(&edges, next);
                    cur = next;
                }
                match max {
                    None => {
                        let edges = self.compile(expr, cur);
                        self.connect(&edges, cur);
                    }
                    Some(max) => {
                        for _ in *min..*max {
                            let next = self.node();
                            self.edge(cur, next, None);
                            let edges = self.compile(expr, cur);
                            self.connect(&edges, next);
                            cur = next;
                        }
                    }
                }
                vec![self.edge(cur, LOOSE, None)]
            }
            Expr::Name(k) => vec![self.edge(from, LOOSE, Some(*k))],
        }
    }
}

impl ContentExpr {
    /// Parse an expression ([module docs](self)). The empty expression
    /// (nothing but white space) allows no child at all.
    ///
    /// # Errors
    ///
    /// [`ContentSyntaxError`] for an expression that does not parse: a
    /// paren left open, a token that cannot stand where it does
    /// (`"| text"`, `"text , image"`), text after the end
    /// (`"text)"`), a malformed count (`"text{x}"`, `"text{2"`).
    pub fn parse(source: &str) -> Result<ContentExpr, ContentSyntaxError> {
        let mut stream = Tokens::new(source);
        if stream.next().is_none() {
            return Ok(ContentExpr {
                source: source.to_owned(),
                names: Vec::new(),
                nfa: vec![Vec::new()],
            });
        }
        let expr = parse_expr(&mut stream)?;
        if stream.next().is_some() {
            return stream.err("Unexpected trailing text");
        }
        let mut builder = Builder {
            nfa: vec![Vec::new()],
        };
        let out = builder.compile(&expr, 0);
        let end = builder.node();
        builder.connect(&out, end);
        let nfa = builder
            .nfa
            .into_iter()
            .map(|edges| {
                edges
                    .into_iter()
                    .map(|(term, to)| {
                        debug_assert_ne!(to, LOOSE, "every edge is connected");
                        Edge { term, to }
                    })
                    .collect()
            })
            .collect();
        Ok(ContentExpr {
            source: source.to_owned(),
            names: stream.names,
            nfa,
        })
    }

    /// The expression as it was written.
    pub fn source(&self) -> &str {
        &self.source
    }

    /// Every name the expression uses, types and groups, in order of
    /// first use.
    pub fn names(&self) -> impl Iterator<Item = &str> {
        self.names.iter().map(String::as_str)
    }

    fn end(&self) -> usize {
        self.nfa.len() - 1
    }

    fn closure(&self, states: impl IntoIterator<Item = usize>) -> Vec<usize> {
        let mut out: Vec<usize> = Vec::new();
        let mut work: Vec<usize> = states.into_iter().collect();
        while let Some(state) = work.pop() {
            if out.contains(&state) {
                continue;
            }
            out.push(state);
            for edge in &self.nfa[state] {
                if edge.term.is_none() {
                    work.push(edge.to);
                }
            }
        }
        out.sort_unstable();
        out
    }

    fn start_states(&self) -> Vec<usize> {
        self.closure([0])
    }

    fn step(&self, states: &[usize], name: &str, types: &dyn ContentTypes) -> Vec<usize> {
        let to = states.iter().flat_map(|&state| {
            self.nfa[state].iter().filter_map(|edge| {
                let term = &self.names[edge.term?];
                types.resolves(term, name).then_some(edge.to)
            })
        });
        self.closure(to.collect::<Vec<_>>())
    }

    fn accepts(&self, states: &[usize]) -> bool {
        states.contains(&self.end())
    }

    pub(crate) fn check(&self, types: &dyn ContentTypes) -> Result<(), String> {
        let every = types.every_type();
        for name in &self.names {
            if !every.iter().any(|(ty, _)| types.resolves(name, ty)) {
                return Err(format!("No inline type or group '{name}' found"));
            }
        }
        let mut seen: Vec<Vec<usize>> = vec![self.start_states()];
        let mut i = 0;
        while i < seen.len() {
            let states = seen[i].clone();
            i += 1;
            let mut dead = !self.accepts(&states);
            let mut ways = Vec::new();
            for (ty, generatable) in &every {
                let next = self.step(&states, ty, types);
                if next.is_empty() {
                    continue;
                }
                ways.push(ty.as_str());
                if *generatable {
                    dead = false;
                }
                if !seen.contains(&next) {
                    seen.push(next);
                }
            }
            if dead {
                return Err(format!(
                    "Only types that cannot be made from nothing ({}) in a required position",
                    ways.join(", ")
                ));
            }
        }
        Ok(())
    }

    /// Match from the start against the types of `schema`
    /// ([`ContentMatch`]).
    pub fn start<'a>(&'a self, schema: &'a crate::model::Schema) -> ContentMatch<'a> {
        ContentMatch {
            expr: self,
            types: schema,
            states: self.start_states(),
        }
    }

    pub(crate) fn matches<'n>(
        &self,
        names: impl IntoIterator<Item = &'n str>,
        types: &dyn ContentTypes,
    ) -> bool {
        let mut states = self.start_states();
        for name in names {
            states = self.step(&states, name, types);
            if states.is_empty() {
                return false;
            }
        }
        self.accepts(&states)
    }
}

impl fmt::Display for ContentExpr {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.write_str(&self.source)
    }
}

/// A place in a content expression after some children: what may come
/// next, and whether the content may end here (ProseMirror's
/// `ContentMatch`). Names resolve against the schema it was made with.
#[derive(Clone)]
pub struct ContentMatch<'a> {
    expr: &'a ContentExpr,
    types: &'a crate::model::Schema,
    states: Vec<usize>,
}

impl fmt::Debug for ContentMatch<'_> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        f.debug_struct("ContentMatch")
            .field("expr", &self.expr.source)
            .field("states", &self.states)
            .field("valid_end", &self.valid_end())
            .finish()
    }
}

impl<'a> ContentMatch<'a> {
    /// The place after one more child of type `name` (`text`,
    /// `hard-break`, an atom family, an inline container type), or `None`
    /// when the expression does not take one here (`matchType`).
    #[must_use]
    pub fn match_type(&self, name: &str) -> Option<ContentMatch<'a>> {
        let states = self.expr.step(&self.states, name, self.types);
        (!states.is_empty()).then_some(ContentMatch {
            expr: self.expr,
            types: self.types,
            states,
        })
    }

    /// The place after a sequence of children, or `None` when one of them
    /// does not match (`matchFragment`).
    #[must_use]
    pub fn match_types<'n>(
        &self,
        names: impl IntoIterator<Item = &'n str>,
    ) -> Option<ContentMatch<'a>> {
        let mut here = self.clone();
        for name in names {
            here = here.match_type(name)?;
        }
        Some(here)
    }

    /// Whether the content may end here (`validEnd`).
    pub fn valid_end(&self) -> bool {
        self.expr.accepts(&self.states)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    struct Types(Vec<(&'static str, &'static [&'static str], bool)>);

    impl ContentTypes for Types {
        fn is_type(&self, name: &str) -> bool {
            self.0.iter().any(|(n, _, _)| *n == name)
        }
        fn in_group(&self, name: &str, group: &str) -> bool {
            self.0
                .iter()
                .any(|(n, groups, _)| *n == name && groups.contains(&group))
        }
        fn every_type(&self) -> Vec<(String, bool)> {
            self.0
                .iter()
                .map(|(n, _, g)| ((*n).to_owned(), *g))
                .collect()
        }
    }

    fn types() -> Types {
        Types(vec![
            ("text", &["inline"], false),
            ("image", &["inline"], true),
            ("member", &[], true),
            ("needs-id", &["inline"], false),
        ])
    }

    fn matches(expr: &str, seq: &str) -> bool {
        ContentExpr::parse(expr)
            .unwrap()
            .matches(seq.split_whitespace(), &types())
    }

    #[test]
    fn the_automaton_is_the_references() {
        let expr = ContentExpr::parse("image*").unwrap();
        assert_eq!(expr.nfa.len(), 3);
        assert_eq!(
            expr.nfa[0],
            vec![Edge { term: None, to: 1 }],
            "the entry goes to the loop on nothing"
        );
        assert_eq!(
            expr.nfa[1],
            vec![
                Edge {
                    term: Some(0),
                    to: 1
                },
                Edge { term: None, to: 2 }
            ]
        );
    }

    #[test]
    fn hyphenated_names_are_one_name() {
        let expr = ContentExpr::parse("(text* ref-member)+").unwrap();
        assert_eq!(expr.names().collect::<Vec<_>>(), ["text", "ref-member"]);
    }

    #[test]
    fn groups_and_types_resolve() {
        assert!(matches("inline*", "text image"));
        assert!(!matches("inline*", "member"));
        assert!(matches("(text* member)+", "text member member"));
        assert!(!matches("(text* member)+", "member text"));
    }

    #[test]
    fn syntax_errors_say_why() {
        let reason = |e: &str| ContentExpr::parse(e).unwrap_err().reason;
        assert_eq!(reason("(text"), "Missing closing paren");
        assert_eq!(reason("text)"), "Unexpected trailing text");
        assert_eq!(reason("| text"), "Unexpected token '|'");
        assert_eq!(reason("text |"), "Unexpected end of the expression");
        assert_eq!(reason("image{x}"), "Expected number, got 'x'");
        assert_eq!(reason("image{2"), "Unclosed braced range");
    }

    #[test]
    fn the_check_finds_unknown_names_and_dead_ends() {
        let check = |e: &str| ContentExpr::parse(e).unwrap().check(&types());
        assert!(check("text*").is_ok());
        assert!(check("(text* member)+").is_ok());
        assert_eq!(
            check("nope*").unwrap_err(),
            "No inline type or group 'nope' found"
        );
        assert!(check("text+").unwrap_err().starts_with("Only types"));
        assert!(
            check("(text | needs-id)+")
                .unwrap_err()
                .contains("text, needs-id")
        );
        assert!(check("needs-id?").is_ok());
    }
}
