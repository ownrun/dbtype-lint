//! Read the patterns in a rule: `LIKE`, `~`, `REGEXP` and `GLOB`.

use regex_syntax::hir::{Class, ClassUnicode, ClassUnicodeRange, Hir, HirKind, Look, Repetition};
use sqlparser::ast::{
    Expr, Function, FunctionArg, FunctionArgExpr, FunctionArguments, Spanned as _,
};

use crate::report::Unreadable;
use crate::sql::database::{Database, mysql_pattern};
use crate::sql::reader::Reader;
use crate::sql::{key, place};
use crate::values::pattern::{Pattern, character};
use crate::values::rule::{Rule, Set};

impl Reader<'_> {
    /// Read `LIKE`: `%` is any text and `_` is any character.
    pub(super) fn like(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let text = self.text(expr)?;
        let is_sqlite = self.database == Database::Sqlite;
        if text.contains('\\') && !is_sqlite {
            return self.refuse(expr, "cannot read a LIKE pattern with an escape");
        }
        if !is_sqlite {
            self.needs_capitals(expr, &text)?;
        }
        let any = Hir::dot(regex_syntax::hir::Dot::AnyChar);
        let parts = text.chars().map(|c| match c {
            '%' => Hir::repetition(Repetition {
                min: 0,
                max: None,
                greedy: true,
                sub: Box::new(any.clone()),
            }),
            '_' => any.clone(),
            // SQLite ignores capitals here, but only those of ASCII.
            c if is_sqlite && c.is_ascii_alphabetic() => {
                let both = [c.to_ascii_uppercase(), c.to_ascii_lowercase()];
                let ranges = both.map(|c| ClassUnicodeRange::new(c, c));
                Hir::class(Class::Unicode(ClassUnicode::new(ranges)))
            }
            c => Hir::literal(c.to_string().into_bytes()),
        });
        let ends = [Look::Start, Look::End].map(Hir::look);
        let [start, end] = ends;
        let whole: Vec<_> = std::iter::once(start)
            .chain(parts)
            .chain(std::iter::once(end))
            .collect();
        match Pattern::new(&Hir::concat(whole)) {
            Some(pattern) => Ok(Rule::pattern(pattern, matches)),
            None => self.refuse(expr, "this pattern is too long"),
        }
    }

    /// Read a pattern. Those of one run of characters become a length and sets, which gives better
    /// messages.
    pub(super) fn pattern(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let pattern = self.text(expr)?;
        // PostgreSQL counts these as control characters in every language setting.
        let control = match self.database {
            Database::Cockroach => r"\u0001-\u001f\u007f",
            _ => r"\u0001-\u001f\u007f-\u009f",
        };
        let plain = pattern.replace("[:cntrl:]", control);
        self.check_syntax(expr, &plain)?;
        self.matching(expr, &plain, matches)
    }

    /// `regexp_like(value, 'a')`, and `regexp_like(value, 'a', 'c')`, which does not ignore capitals.
    pub(super) fn regexp_like(
        &self,
        expr: &Expr,
        call: &Function,
        matches: bool,
    ) -> Result<Rule, Unreadable> {
        let arguments = match &call.args {
            FunctionArguments::List(list) => &list.args[..],
            _ => &[],
        };
        let arguments: Vec<_> = arguments
            .iter()
            .filter_map(|argument| match argument {
                FunctionArg::Unnamed(FunctionArgExpr::Expr(expr)) => Some(expr),
                _ => None,
            })
            .collect();
        let is_it = self.database == Database::Mysql && key(&call.name) == "regexp_like";
        match arguments[..] {
            [subject, pattern] if is_it && self.is(subject, "value") => {
                self.regexp(pattern, matches, false)
            }
            [subject, pattern, flags]
                if is_it && self.is(subject, "value") && self.text(flags)? == "c" =>
            {
                self.regexp(pattern, matches, true)
            }
            _ => self.refuse(expr, "cannot read this rule"),
        }
    }

    /// Read `REGEXP` of MySQL.
    pub(super) fn regexp(
        &self,
        expr: &Expr,
        matches: bool,
        has_capitals: bool,
    ) -> Result<Rule, Unreadable> {
        let pattern = self.text(expr)?;
        let is_maria = self.database == Database::Mariadb;
        if pattern.is_empty() && !is_maria {
            return self.refuse(expr, "MySQL gives an error for an empty pattern");
        }
        if !has_capitals {
            self.needs_capitals(expr, &pattern)?;
        }
        let Some((plain, has_end)) = mysql_pattern(&pattern, self.takes_line, is_maria) else {
            return self.refuse(expr, "cannot read this pattern");
        };
        if has_end && matches {
            *self.line_end.borrow_mut() = Some(Unreadable {
                what: r"in MySQL, `$` also accepts a line end after the text, and `\z` does not"
                    .to_owned(),
                place: place(self.path, expr.span()),
            });
        }
        self.matching(expr, &plain, matches)
    }

    /// Read `GLOB`: `*` is any text, `?` is any character, and `[a-z]` is one of these.
    pub(super) fn glob(&self, expr: &Expr, matches: bool) -> Result<Rule, Unreadable> {
        let text = self.text(expr)?;
        let inner = text.trim_start_matches('*');
        let start = if inner.len() == text.len() { "^" } else { "" };
        let body = inner.trim_end_matches('*');
        let end = if body.len() == inner.len() { "$" } else { "" };
        if body.is_empty() && inner.len() < text.len() {
            return self.refuse(expr, "this pattern accepts every text");
        }
        let mut pattern = start.to_owned();
        let mut chars = body.chars().peekable();
        while let Some(c) = chars.next() {
            match c {
                '*' => pattern.push_str(".*"),
                '?' => pattern.push('.'),
                '[' => {
                    pattern.push('[');
                    if chars.next_if_eq(&'^').is_some() {
                        pattern.push('^');
                    }
                    // A bracket at the start is one of the characters.
                    let mut is_first = true;
                    loop {
                        match chars.next() {
                            Some(']') if !is_first => break,
                            Some('-') if !is_first && chars.peek() != Some(&']') => {
                                pattern.push('-');
                            }
                            Some(c) => pattern.push_str(&format!("\\x{{{:x}}}", u32::from(c))),
                            None => return self.refuse(expr, "this pattern has no end"),
                        }
                        is_first = false;
                    }
                    pattern.push(']');
                }
                c => pattern.push_str(&regex_syntax::escape(&c.to_string())),
            }
        }
        pattern.push_str(end);
        self.matching(expr, &pattern, matches)
    }

    fn matching(&self, expr: &Expr, plain: &str, matches: bool) -> Result<Rule, Unreadable> {
        let parsed = regex_syntax::ParserBuilder::new()
            .dot_matches_new_line(self.database != Database::Cockroach)
            .build()
            .parse(plain);
        let hir = match parsed {
            Ok(hir) => hir,
            Err(err) => return self.refuse(expr, format!("cannot read this pattern: {err}")),
        };
        let parts = match hir.kind() {
            HirKind::Concat(parts) => parts.iter().collect(),
            _ => vec![&hir],
        };
        let is_look = |part: Option<&&Hir>, look: Look| {
            part.is_some_and(|part| matches!(part.kind(), HirKind::Look(found) if *found == look))
        };
        let from_start = is_look(parts.first(), Look::Start);
        let to_end = is_look(parts.last(), Look::End);
        let body: Vec<_> = parts
            .into_iter()
            .filter(|part| !matches!(part.kind(), HirKind::Look(Look::Start | Look::End)))
            .collect();
        let rule = match (matches, from_start, to_end, &body[..]) {
            // One such character anywhere.
            (true, false, false, [one]) => character(one).map(|set| Rule::beyond(set.not())),
            (false, false, false, [one]) => character(one).map(|set| Rule::every(set.not())),
            (false, true, false, [one]) => character(one).map(|set| Rule::first(set.not())),
            (false, false, true, [one]) => character(one).map(|set| Rule::last(set.not())),
            (true, true, true, [one]) => match run(one) {
                Some((set, min, max)) => Some(Rule::every(set).and(&Rule::length(min, max))),
                None => character(one).map(|set| Rule::first(set).and(&Rule::length(1, Some(1)))),
            },
            (true, true, true, [one, more]) => {
                character(one)
                    .zip(run(more))
                    .map(|(first, (rest, min, max))| {
                        Rule::first(first)
                            .and(&Rule::rest(rest))
                            .and(&Rule::length(min + 1, max.map(|max| max + 1)))
                    })
            }
            _ => None,
        };
        let whole = || Some(Rule::pattern(Pattern::new(&hir)?, matches));
        rule.or_else(whole).map_or_else(
            || {
                self.refuse(
                    expr,
                    "this pattern is too long, or has `^` or `$` in its middle",
                )
            },
            Ok,
        )
    }

    /// Refuse syntax that PostgreSQL and the pattern parser understand differently.
    fn check_syntax(&self, expr: &Expr, pattern: &str) -> Result<(), Unreadable> {
        let escapes = pattern
            .split('\\')
            .skip(1)
            .filter_map(|after| after.chars().next())
            .any(|c| c.is_ascii_alphanumeric() && !matches!(c, 'u' | 'U'));
        let differs = ["[:", "[.", "[=", "&&", "--", "~~", "(?"]
            .into_iter()
            .any(|syntax| pattern.contains(syntax));
        if escapes || differs {
            return self.refuse(
                expr,
                "this pattern can depend on the database or its language",
            );
        }
        Ok(())
    }
}

fn run(hir: &Hir) -> Option<(Set, usize, Option<usize>)> {
    let HirKind::Repetition(Repetition { min, max, sub, .. }) = hir.kind() else {
        return None;
    };
    let max = max.map(usize::try_from).transpose().ok()?;
    Some((character(sub)?, usize::try_from(*min).ok()?, max))
}
