//! Read the conditions in a Go function, and what they say about the value.

use std::collections::BTreeSet;

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Literal, children, unescaped};
use crate::go::body::{Body, CONDITION, Known, Measure};
use crate::values::amount::Amounts;
use crate::values::checks::{self, Test, compared_with, turned};
use crate::values::rule::{Rule, Set};

impl<'a> Body<'a> {
    /// The expression without brackets and conversions such as `string(s)`.
    fn plain<'n>(&self, node: Node<'n>) -> Node<'n> {
        let inner = match node.kind() {
            "parenthesized_expression" => children(node).first().copied(),
            "unary_expression" if self.file.text(node).starts_with('*') => {
                node.child_by_field_name("operand")
            }
            "type_conversion_expression" => node
                .child_by_field_name("operand")
                .filter(|_| self.is_conversion(node, "type")),
            "call_expression" if self.is_conversion(node, "function") => {
                match part_list(node)[..] {
                    [only] => Some(only),
                    _ => None,
                }
            }
            _ => None,
        };
        inner.map_or(node, |inner| self.plain(inner))
    }

    /// A conversion to a text or to the type. One to a smaller number can change it.
    fn is_conversion(&self, node: Node<'_>, part: &str) -> bool {
        let ty = node.child_by_field_name(part).map(|ty| self.file.text(ty));
        ty.is_some_and(|ty| ["string", "[]byte", "int64", self.ty].contains(&ty))
    }

    pub(super) fn is_value(&self, node: Node<'_>) -> bool {
        self.names.contains(self.file.text(self.plain(node)))
    }

    /// What `strings.TrimSpace(s)` leaves as it is.
    pub(super) fn clean(&self, node: Node<'_>) -> Option<Rule> {
        let node = self.plain(node);
        let function = node.child_by_field_name("function")?;
        let [argument] = part_list(node)[..] else {
            return None;
        };
        let own = match self.file.text(function) {
            "strings.TrimSpace" => Rule::trimmed(&Set::of(char::is_whitespace)),
            "strings.ToLower" => {
                Rule::every(Set::of(|c| c != '\u{130}' && c.to_lowercase().eq([c])))
            }
            // A letter such as `ß` stays, because its capital has two characters. Those of Greek
            // with an iota below have one more, which is a single character.
            "strings.ToUpper" => Rule::every(Set::of(|c| {
                let mut upper = c.to_uppercase();
                let is_same = upper.next() == Some(c);
                let has_iota = matches!(u32::from(c), 0x1f80..=0x1faf if u32::from(c) & 8 == 0)
                    || "\u{1fb3}\u{1fc3}\u{1ff3}".contains(c);
                is_same || (upper.next().is_some() && !has_iota)
            })),
            _ => return None,
        };
        match self.is_value(argument) {
            true => Some(own),
            false => Some(self.clean(argument)?.and(&own)),
        }
    }

    pub(super) fn measure(&self, node: Node<'_>) -> Option<Measure> {
        let node = self.plain(node);
        if self.is_value(node) {
            return Some(Measure::Value);
        }
        if let Some(Known::Measure(measure)) = self.known.get(self.file.text(node)) {
            return Some(*measure);
        }
        let function = self.file.text(node.child_by_field_name("function")?);
        let [argument] = part_list(node)[..] else {
            return None;
        };
        let text = self.file.text(argument);
        let is_runes =
            argument.kind() == "type_conversion_expression" && text.starts_with("[]rune(");
        match function {
            "len" if is_runes => {
                let inner = argument.child_by_field_name("operand")?;
                self.is_value(inner).then_some(Measure::Characters)
            }
            "utf8.RuneCountInString" if self.is_value(argument) => Some(Measure::Characters),
            "len" if self.is_value(argument) => Some(Measure::Bytes),
            "len" | "utf8.RuneCountInString" => {
                self.is_trimmed(argument).then_some(Measure::Trimmed)
            }
            _ => None,
        }
    }

    fn is_trimmed(&self, node: Node<'_>) -> bool {
        let is_trim = |function| self.file.text(function) == "strings.TrimSpace";
        node.child_by_field_name("function").is_some_and(is_trim)
            && matches!(part_list(node)[..], [one] if self.is_value(one))
    }

    /// When the error is `nil`.
    pub(super) fn is_nil(&self, node: Node<'_>) -> Test {
        let text = self.file.text(node);
        let last = |text: &str| text.rsplit('.').next().unwrap_or_default().to_owned();
        match node.kind() {
            "nil" => Test::Always,
            "identifier" => match self.known.get(text) {
                Some(Known::Test(test)) => test.clone(),
                _ if text.starts_with("Err") => Test::Never,
                _ => self.unread(node),
            },
            "selector_expression" if last(text).starts_with("Err") => Test::Never,
            "unary_expression" if text.starts_with('&') => Test::Never,
            "composite_literal" => Test::Never,
            "call_expression" => {
                let function = node.child_by_field_name("function");
                let name = function.map_or("", |function| self.file.text(function));
                match self.called(node) {
                    Some(test) => test,
                    None if ["New", "Errorf"].contains(&&*last(name)) => Test::Never,
                    None => self.unread(node),
                }
            }
            _ => self.unread(node),
        }
    }

    pub(super) fn test(&self, node: Node<'_>) -> Test {
        let text = self.file.text(node);
        let part = |name: &str| node.child_by_field_name(name);
        match node.kind() {
            "true" => Test::Always,
            "false" => Test::Never,
            "parenthesized_expression" => {
                let inner = children(node).first().copied();
                inner.map_or_else(|| self.unread(node), |inner| self.test(inner))
            }
            "unary_expression" if text.starts_with('!') => {
                let inner = part("operand");
                inner.map_or_else(|| self.unread(node), |inner| self.test(inner).not())
            }
            "identifier" => match self.known.get(text) {
                Some(Known::Test(test)) => test.clone(),
                _ => self.unread(node),
            },
            "binary_expression" => {
                let (Some(left), Some(right), Some(op)) =
                    (part("left"), part("right"), part("operator"))
                else {
                    return self.unread(node);
                };
                match self.file.text(op) {
                    "&&" => self.test(left).and(self.test(right)),
                    "||" => self.test(left).or(self.test(right)),
                    op => self
                        .compared(left, op, right)
                        .or_else(|| self.compared(right, turned(op), left))
                        .unwrap_or_else(|| self.unread(node)),
                }
            }
            "index_expression" => self
                .looked_up(node, true)
                .unwrap_or_else(|| self.unread(node)),
            "call_expression" => self.called(node).unwrap_or_else(|| self.unread(node)),
            _ => self.unread(node),
        }
    }

    pub(super) fn compared(&self, left: Node<'_>, op: &str, right: Node<'_>) -> Option<Test> {
        let is_equal = match op {
            "==" => Some(true),
            "!=" => Some(false),
            _ => None,
        };
        let answered = |test: Test| match is_equal {
            Some(true) => Some(test),
            Some(false) => Some(test.not()),
            None => None,
        };
        if right.kind() == "nil" {
            let test = match self.file.text(left) {
                name if left.kind() == "identifier" => match self.known.get(name)? {
                    Known::Test(test) => test.clone(),
                    Known::Measure(_) => return None,
                },
                _ => self.called(left)?,
            };
            return answered(test);
        }
        // `strings.TrimSpace(s) == s`
        if self.is_value(right)
            && let Some(rule) = self.clean(left)
        {
            return answered(Test::Only(Values::Text(rule), self.refuse(left, CONDITION)));
        }
        let limit = self.package.constant(self.file, right)?;
        let blank = || Test::every(&Set::of(char::is_whitespace));
        if self.is_trimmed(left) && limit == Literal::Text(String::new()) {
            return answered(blank());
        }
        let measure = self.measure(left)?;
        if measure == Measure::Value && is_equal.is_some() {
            return answered(Test::listed(&BTreeSet::from([limit]))?);
        }
        let Literal::Number(limit) = limit else {
            return None;
        };
        let amounts = compared_with(op, limit)?;
        Some(match measure {
            Measure::Value => Test::number(&amounts),
            Measure::Characters => Test::length(&amounts),
            Measure::Bytes => Test::units(amounts, 4, self.file.place(left)),
            Measure::Trimmed => {
                let lengths = Amounts::from(0);
                if amounts.and(&lengths) == Amounts::one(0) {
                    blank()
                } else if amounts.and(&lengths) == Amounts::from(1) {
                    blank().not()
                } else {
                    return None;
                }
            }
        })
    }

    /// `allowed[s]`, or whether the key is there.
    pub(super) fn looked_up(&self, node: Node<'_>, is_answer: bool) -> Option<Test> {
        let (map, index) = (
            node.child_by_field_name("operand")?,
            node.child_by_field_name("index")?,
        );
        if !self.is_value(index) {
            return None;
        }
        self.with_variable(map, &|body, value| {
            let mut keys = BTreeSet::new();
            for pair in children(value.child_by_field_name("body")?) {
                let (key, answer) = (
                    pair.child_by_field_name("key")?,
                    pair.child_by_field_name("value")?,
                );
                if is_answer && body.file.text(answer) != "true" {
                    return None;
                }
                keys.insert(body.package.constant(body.file, body.unwrapped(key))?);
            }
            Test::listed(&keys)
        })
    }

    /// The value of a variable of the package, or the expression itself.
    fn with_variable<T>(
        &self,
        node: Node<'_>,
        read: &dyn Fn(&Self, Node<'_>) -> Option<T>,
    ) -> Option<T> {
        if node.kind() != "identifier" {
            return read(self, node);
        }
        let name = self.file.text(node);
        let source = self.package.variables.get(name)?;
        let tree = source
            .file
            .parse_part(&tree_sitter_go::LANGUAGE.into(), source.range)?;
        let mut inner = self.inner();
        inner.file = source.file;
        let mut open = vec![tree.root_node()];
        while let Some(node) = open.pop() {
            if node.kind() == "var_spec"
                && inner.file.text(node.child_by_field_name("name")?) == name
            {
                let value = node.child_by_field_name("value")?;
                return read(&inner, *children(value).first()?);
            }
            open.extend(children(node));
        }
        None
    }

    /// Calls that answer something about the value.
    pub(super) fn called(&self, node: Node<'_>) -> Option<Test> {
        let function = node.child_by_field_name("function")?;
        let arguments = part_list(node);
        let name = self.file.text(function);
        let known = match arguments[..] {
            // `status.IsValid()`
            [] => {
                let of = function.child_by_field_name("operand")?;
                let method = self.file.text(function.child_by_field_name("field")?);
                return match self.is_value(of) {
                    true => self.follow(self.ty, method),
                    false => None,
                };
            }
            [value] if function.kind() == "identifier" && self.is_value(value) => {
                return self.follow("", name);
            }
            // `pattern.MatchString(s)`
            [value] if self.is_value(value) => {
                let (of, method) = (
                    function.child_by_field_name("operand")?,
                    function.child_by_field_name("field")?,
                );
                if !["MatchString", "Match"].contains(&self.file.text(method)) {
                    return None;
                }
                return self.with_variable(of, &|body, value| {
                    let function = body.file.text(value.child_by_field_name("function")?);
                    let [pattern] = part_list(value)[..] else {
                        return None;
                    };
                    match (function, body.package.constant(body.file, pattern)?) {
                        ("regexp.MustCompile", Literal::Text(text)) => Test::go_pattern(&text),
                        _ => None,
                    }
                });
            }
            [value, other] if self.is_value(value) => (name, other),
            [other, value] if self.is_value(value) => (name, other),
            _ => return None,
        };
        let is_first = self.is_value(arguments[0]);
        match known {
            ("slices.Contains", list) if !is_first => self.with_variable(list, &|body, list| {
                let items = children(list.child_by_field_name("body")?);
                let items = items.into_iter();
                let items = items.map(|one| body.package.constant(body.file, body.unwrapped(one)));
                Test::listed(&items.collect::<Option<_>>()?)
            }),
            ("strings.ContainsRune", rune) if is_first => {
                let set = Set::of(|c| Some(c) == rune_of(self.file, rune));
                rune_of(self.file, rune).map(|_| Test::every(&set.not()).not())
            }
            (_, other) if is_first => {
                let Literal::Text(text) = self.package.constant(self.file, other)? else {
                    return None;
                };
                match name {
                    "strings.HasPrefix" => Test::part(&text, true, false),
                    "strings.HasSuffix" => Test::part(&text, false, true),
                    "strings.Contains" => Test::part(&text, false, false),
                    "strings.ContainsAny" => {
                        let set = Set::of(|c| text.contains(c));
                        Some(Test::every(&set.not()).not())
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }

    /// The answer of another function of the package.
    fn follow(&self, owner: &str, name: &str) -> Option<Test> {
        let key = (owner.to_owned(), name.to_owned());
        let (source, returns) = self.package.functions.get(&key)?;
        if self.depth > 10 {
            return None;
        }
        let mut inner = Self::new(self.package, source.file, self.ty, self.field);
        inner.depth = self.depth + 1;
        let (steps, _, place) = inner.steps(*source, returns).ok()?;
        checks::test_of(&steps, &place).ok()
    }

    /// The characters that pass `for _, r := range s { if … { return … } }`.
    pub(super) fn every(&self, node: Node<'_>) -> Option<Set> {
        let mut parts = children(node).into_iter();
        let range = parts.find(|one| one.kind() == "range_clause")?;
        let names = children(range.child_by_field_name("left")?);
        let [index, rune] = names[..] else {
            return None;
        };
        let of = range.child_by_field_name("right")?;
        if self.file.text(index) != "_" || !self.is_value(of) || self.is_bytes(of) {
            return None;
        }
        let rune = self.file.text(rune);
        let body = node.child_by_field_name("body")?;
        let mut all = Set::all();
        for statement in children(body).into_iter().flat_map(children) {
            let refuses = statement.child_by_field_name("consequence")?;
            let is_plain = statement.kind() == "if_statement"
                && statement.child_by_field_name("alternative").is_none()
                && statement.child_by_field_name("initializer").is_none();
            let ends = children(refuses)
                .into_iter()
                .flat_map(children)
                .collect::<Vec<_>>();
            let [only] = ends[..] else {
                return None;
            };
            let last = *children(*children(only).first()?).last()?;
            let is_refused = only.kind() == "return_statement"
                && (last.kind() == "false" || matches!(self.is_nil(last), Test::Never));
            if !is_plain || !is_refused {
                return None;
            }
            let test = statement.child_by_field_name("condition")?;
            all = all.minus(&self.characters(test, rune)?);
        }
        Some(all)
    }

    fn is_bytes(&self, node: Node<'_>) -> bool {
        self.file.text(node).starts_with("[]byte(")
    }

    /// The characters that a condition is true for.
    fn characters(&self, node: Node<'_>, rune: &str) -> Option<Set> {
        let part = |name: &str| node.child_by_field_name(name);
        let is_rune = |node: Node<'_>| self.file.text(node) == rune;
        match node.kind() {
            "parenthesized_expression" => self.characters(*children(node).first()?, rune),
            "unary_expression" if self.file.text(node).starts_with('!') => {
                Some(self.characters(part("operand")?, rune)?.not())
            }
            "binary_expression" => {
                let (left, right) = (part("left")?, part("right")?);
                let op = self.file.text(part("operator")?);
                match op {
                    "&&" => {
                        let left = self.characters(left, rune)?;
                        return Some(left.and(&self.characters(right, rune)?));
                    }
                    "||" => {
                        let left = self.characters(left, rune)?;
                        return Some(left.or(&self.characters(right, rune)?));
                    }
                    _ => {}
                }
                let (op, limit) = match (is_rune(left), is_rune(right)) {
                    (true, false) => (op, right),
                    (false, true) => (turned(op), left),
                    _ => return None,
                };
                let limit = match rune_of(self.file, limit) {
                    Some(c) => i128::from(u32::from(c)),
                    None => match self.package.constant(self.file, limit)? {
                        Literal::Number(number) => number,
                        Literal::Text(_) => return None,
                    },
                };
                let amounts = compared_with(op, limit)?;
                Some(Set::of(|c| amounts.has(u32::from(c).into())))
            }
            "call_expression" => {
                let arguments = part_list(node);
                let name = self.file.text(part("function")?);
                match arguments[..] {
                    [only] if is_rune(only) => match name {
                        "unicode.IsLetter" => checks::class(r"\p{L}"),
                        "unicode.IsDigit" => checks::class(r"\p{Nd}"),
                        "unicode.IsNumber" => checks::class(r"\p{N}"),
                        "unicode.IsUpper" => checks::class(r"\p{Lu}"),
                        "unicode.IsLower" => checks::class(r"\p{Ll}"),
                        "unicode.IsControl" => checks::class(r"\p{Cc}"),
                        "unicode.IsSpace" => Some(Set::of(char::is_whitespace)),
                        _ => None,
                    },
                    [text, only] if is_rune(only) && name == "strings.ContainsRune" => {
                        match self.package.constant(self.file, text)? {
                            Literal::Text(text) => Some(Set::of(|c| text.contains(c))),
                            Literal::Number(_) => None,
                        }
                    }
                    _ => None,
                }
            }
            _ => None,
        }
    }
}
/// The arguments of a call.
pub(super) fn part_list(node: Node<'_>) -> Vec<Node<'_>> {
    let list = node.child_by_field_name("arguments");
    list.map(children).unwrap_or_default()
}

fn rune_of(file: File<'_>, node: Node<'_>) -> Option<char> {
    if node.kind() != "rune_literal" {
        return None;
    }
    let text = file.text(node).strip_prefix('\'')?.strip_suffix('\'')?;
    let text = unescaped(text)?;
    let mut chars = text.chars();
    chars.next().filter(|_| chars.next().is_none())
}
