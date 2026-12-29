//! Read what a Go function checks, such as `NewSlug` or `IsValid`.

use std::collections::{BTreeMap, BTreeSet};

use tree_sitter::Node;

use crate::Values;
use crate::code::{File, Literal, Source, children, unescaped};
use crate::go::{Package, basic, only_input};
use crate::report::{Place, Unreadable};
use crate::rust::Reading;
use crate::values::amount::Amounts;
use crate::values::checks::{self, Step, Test, compared_with, turned};
use crate::values::rule::{Rule, Set};

/// What a function gives back.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Returns {
    Bool,
    Error,
    /// `(Slug, error)` or `(Slug, bool)`
    Made {
        ty: String,
        is_error: bool,
    },
}

impl Returns {
    pub fn new(text: &str) -> Option<Self> {
        match text {
            "bool" => return Some(Self::Bool),
            "error" => return Some(Self::Error),
            _ => {}
        }
        let parts = text.strip_prefix('(')?.strip_suffix(')')?.split(',');
        // The results can have names.
        let parts = parts.filter_map(|part| part.split_whitespace().last());
        match parts.collect::<Vec<_>>()[..] {
            ["error"] => Some(Self::Error),
            ["bool"] => Some(Self::Bool),
            [ty, last @ ("error" | "bool")] => Some(Self::Made {
                ty: ty.trim_start_matches('*').to_owned(),
                is_error: last == "error",
            }),
            _ => None,
        }
    }
}

/// What is known about a variable of the function.
#[derive(Debug, Clone)]
enum Known {
    /// A `bool`, or an `error` that is `nil` if the test is true.
    Test(Test),
    Measure(Measure),
}

/// What a comparison is about.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Measure {
    Value,
    Characters,
    Bytes,
    /// The length of the text without the spaces around it, of which only zero is known.
    Trimmed,
}

/// The function that is being read.
pub struct Body<'a> {
    package: &'a Package<'a>,
    file: File<'a>,
    ty: &'a str,
    /// The field of a struct that holds the value.
    field: Option<&'a str>,
    /// What the code calls the value.
    names: BTreeSet<String>,
    known: BTreeMap<String, Known>,
    depth: u8,
    /// Inside of an `if`, a change to a variable is only made sometimes.
    is_branch: bool,
}

const CONDITION: &str = "cannot read this condition";
const STEP: &str = "cannot read this step";

impl<'a> Body<'a> {
    pub fn new(
        package: &'a Package<'a>,
        file: File<'a>,
        ty: &'a str,
        field: Option<&'a str>,
    ) -> Self {
        Self {
            package,
            file,
            ty,
            field,
            names: BTreeSet::new(),
            known: BTreeMap::new(),
            depth: 0,
            is_branch: false,
        }
    }

    fn refuse(&self, node: Node<'_>, what: &str) -> Unreadable {
        Unreadable {
            what: what.to_owned(),
            place: self.file.place(node),
        }
    }

    fn unread(&self, node: Node<'_>) -> Test {
        Test::Unread(self.refuse(node, CONDITION))
    }

    /// The steps of the function, all values that it can get if they are not those of the type, and
    /// the place of its name.
    pub fn steps(
        &mut self,
        source: Source<'a>,
        returns: &Returns,
    ) -> Result<(Vec<Step>, Option<Values>, Place), Unreadable> {
        let gone = || Unreadable {
            what: "cannot read this function".to_owned(),
            place: Place {
                path: std::sync::Arc::clone(source.file.path),
                line: source.range.start_point.row + 1,
                column: 1,
                width: 4,
            },
        };
        let grammar = tree_sitter_go::LANGUAGE.into();
        let tree = source.file.parse_part(&grammar, source.range);
        let tree = tree.ok_or_else(gone)?;
        let node = children(tree.root_node()).first().copied();
        let node = node.filter(|node| !node.has_error()).ok_or_else(gone)?;
        let part = |name: &str| node.child_by_field_name(name).ok_or_else(gone);
        let (name, body) = (part("name")?, part("body")?);
        let receiver = node.child_by_field_name("receiver");
        let input = match receiver {
            Some(receiver) if children(part("parameters")?).is_empty() => {
                let input = children(receiver).first().copied();
                input.and_then(|input| input.child_by_field_name("type"))
            }
            Some(_) => None,
            None => only_input(node),
        };
        let input =
            input.ok_or_else(|| self.refuse(name, "this function does not take one value"))?;
        let ty = self.file.text(input).trim_start_matches('*');
        let given = basic(ty).filter(|values| !matches!(values, Values::Bytes(_)));
        if given.is_none() && ty != self.ty {
            return Err(self.refuse(input, "this function takes something else"));
        }
        let own = input
            .parent()
            .and_then(|input| input.child_by_field_name("name"));
        if let Some(own) = own {
            let own = self.file.text(own);
            self.names.insert(match self.field {
                Some(field) if ty == self.ty => format!("{own}.{field}"),
                _ => own.to_owned(),
            });
        }
        Ok((self.block(body, returns)?, given, self.file.place(name)))
    }

    fn block(&mut self, node: Node<'_>, returns: &Returns) -> Result<Vec<Step>, Unreadable> {
        let mut steps = Vec::new();
        let lists = children(node).into_iter().flat_map(|one| match one.kind() {
            "statement_list" => children(one),
            _ => vec![one],
        });
        for statement in lists {
            self.statement(statement, returns, &mut steps)?;
        }
        Ok(steps)
    }

    fn statement(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let part = |name: &str| node.child_by_field_name(name);
        match node.kind() {
            "return_statement" => self.answer(node, returns, steps),
            "if_statement" => {
                if let Some(first) = part("initializer") {
                    self.statement(first, returns, steps)?;
                }
                let test = part("condition").map_or(Test::Always, |test| self.test(test));
                let branch = |name: &str| {
                    let Some(node) = node.child_by_field_name(name) else {
                        return Ok(Vec::new());
                    };
                    let mut inner = self.inner();
                    if node.kind() == "if_statement" {
                        let mut steps = Vec::new();
                        inner.statement(node, returns, &mut steps)?;
                        return Ok(steps);
                    }
                    inner.block(node, returns)
                };
                steps.push(Step::If(
                    test,
                    branch("consequence")?,
                    branch("alternative")?,
                ));
                Ok(())
            }
            "short_var_declaration" | "assignment_statement" => {
                let lists = part("left").zip(part("right"));
                let Some((left, right)) = lists else {
                    return Err(self.refuse(node, STEP));
                };
                self.assign(node, (&children(left), &children(right)), steps)
            }
            "expression_switch_statement" => self.switch(node, returns, steps),
            "for_statement" => {
                let Some(set) = self.every(node) else {
                    return self.harmless(node, returns, steps);
                };
                steps.push(Step::Must(Test::every(&set)));
                Ok(())
            }
            "expression_statement" if self.file.text(node).starts_with("panic(") => {
                steps.push(Step::Accept(Test::Never));
                Ok(())
            }
            _ => self.harmless(node, returns, steps),
        }
    }

    /// The same names. What a branch adds to them ends with it.
    fn inner(&self) -> Self {
        Self {
            names: self.names.clone(),
            known: self.known.clone(),
            is_branch: true,
            ..*self
        }
    }

    /// A step that the linter cannot read. It must not accept the value or change it.
    fn harmless(
        &self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let mut open = vec![node];
        let mut calls = false;
        while let Some(node) = open.pop() {
            let left = node.child_by_field_name("left");
            let changes = matches!(
                node.kind(),
                "assignment_statement" | "short_var_declaration"
            ) && left.is_some_and(|left| {
                let mut names = children(left).into_iter();
                names.any(|name| {
                    let name = self.file.text(name);
                    self.names.contains(name) || self.known.contains_key(name)
                })
            });
            let mut answer = Vec::new();
            if node.kind() == "return_statement" {
                self.inner().answer(node, returns, &mut answer)?;
                calls = true;
            }
            let refuses = matches!(answer[..], [] | [Step::Accept(Test::Never)]);
            if changes || !refuses || node.kind() == "goto_statement" {
                return Err(self.refuse(node, STEP));
            }
            // `mustBeShort(s)` can stop the program.
            calls |= node.kind() == "call_expression"
                && part_list(node).iter().any(|one| self.is_value(*one));
            open.extend(children(node));
        }
        if calls {
            steps.push(Step::Must(Test::Unread(self.refuse(node, STEP))));
        }
        Ok(())
    }

    fn assign(
        &mut self,
        node: Node<'_>,
        (left, right): (&[Node<'_>], &[Node<'_>]),
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let names: Vec<_> = left
            .iter()
            .map(|one| self.file.text(*one).to_owned())
            .collect();
        let is_later = |name: &String| self.is_branch && self.known.contains_key(name);
        let is_known = names.iter().any(|name| {
            self.names.contains(name) || (node.kind() == "assignment_statement" && is_later(name))
        });
        names.iter().for_each(|name| {
            self.known.remove(name);
        });
        let ([name, ..], [value]) = (&names[..], right) else {
            return match is_known {
                true => Err(self.refuse(node, STEP)),
                false => Ok(()),
            };
        };
        if names.len() == 1 {
            if self.is_value(*value) {
                self.names.insert(name.clone());
                return Ok(());
            }
            if let Some(rule) = self.clean(*value) {
                self.names = BTreeSet::from([name.clone()]);
                self.known.clear();
                steps.push(Step::Clean(rule, self.file.place(*value)));
                return Ok(());
            }
        }
        if is_known {
            return Err(self.refuse(node, STEP));
        }
        let known = match &names[..] {
            [_] => match self.measure(*value) {
                Some(measure) => Some(Known::Measure(measure)),
                None => match self.test(*value) {
                    Test::Unread(_) => None,
                    test => Some(Known::Test(test)),
                },
            },
            // `_, ok := allowed[s]`, `_, err := ParseSlug(s)`
            [.., last] => {
                let test = self
                    .looked_up(*value, false)
                    .or_else(|| self.called(*value));
                test.map(Known::Test).inspect(|known| {
                    self.known.insert(last.clone(), known.clone());
                });
                return Ok(());
            }
            [] => None,
        };
        if let Some(known) = known {
            self.known.insert(name.clone(), known);
        }
        Ok(())
    }

    fn answer(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let values: Vec<_> = children(node).into_iter().flat_map(children).collect();
        let test = match (returns, &values[..]) {
            (Returns::Bool, [value]) => self.test(*value),
            (Returns::Error, [value]) => self.is_nil(*value),
            (Returns::Made { is_error, .. }, [made, last]) => {
                let test = match is_error {
                    true => self.is_nil(*last),
                    false => self.test(*last),
                };
                if matches!(test, Test::Never) {
                    test
                } else {
                    return self.make(*made, test, steps);
                }
            }
            // `return ParseSlug(s)`
            (Returns::Made { .. }, [value]) => {
                self.called(*value).unwrap_or_else(|| self.unread(*value))
            }
            _ => return Err(self.refuse(node, STEP)),
        };
        steps.push(Step::Accept(test));
        Ok(())
    }

    /// `return Slug(s), nil`
    fn make(&self, node: Node<'_>, test: Test, steps: &mut Vec<Step>) -> Result<(), Unreadable> {
        let made = self.unwrapped(node);
        if self.is_value(made) {
            steps.push(Step::Accept(test));
            return Ok(());
        }
        if let Some(literal) = self.package.constant(self.file, made) {
            steps.extend([Step::Must(test), Step::Make(literal)]);
            return Ok(());
        }
        match self.clean(made) {
            Some(rule) => {
                steps.push(Step::Clean(rule, self.file.place(made)));
                steps.push(Step::Accept(test));
                Ok(())
            }
            None => Err(self.refuse(node, "cannot tell what this function makes")),
        }
    }

    /// The value in `&Slug{value: s}`.
    fn unwrapped<'n>(&self, node: Node<'n>) -> Node<'n> {
        let inner = match node.kind() {
            "unary_expression" if self.file.text(node).starts_with('&') => {
                node.child_by_field_name("operand")
            }
            "composite_literal" => {
                node.child_by_field_name("body")
                    .and_then(|body| match children(body)[..] {
                        [only] if only.kind() == "keyed_element" => {
                            only.child_by_field_name("value")
                        }
                        [only] => Some(only),
                        _ => None,
                    })
            }
            "literal_element" => children(node).first().copied(),
            _ => None,
        };
        inner.map_or(node, |inner| self.unwrapped(inner))
    }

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

    fn is_value(&self, node: Node<'_>) -> bool {
        self.names.contains(self.file.text(self.plain(node)))
    }

    /// What `strings.TrimSpace(s)` leaves as it is.
    fn clean(&self, node: Node<'_>) -> Option<Rule> {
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

    fn measure(&self, node: Node<'_>) -> Option<Measure> {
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
    fn is_nil(&self, node: Node<'_>) -> Test {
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

    fn test(&self, node: Node<'_>) -> Test {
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

    fn compared(&self, left: Node<'_>, op: &str, right: Node<'_>) -> Option<Test> {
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
    fn looked_up(&self, node: Node<'_>, is_answer: bool) -> Option<Test> {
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
    fn called(&self, node: Node<'_>) -> Option<Test> {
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

    fn switch(
        &mut self,
        node: Node<'_>,
        returns: &Returns,
        steps: &mut Vec<Step>,
    ) -> Result<(), Unreadable> {
        let value = node.child_by_field_name("value");
        if let Some(first) = node.child_by_field_name("initializer") {
            self.statement(first, returns, steps)?;
        }
        let mut last = Vec::new();
        let mut cases = Vec::new();
        for case in children(node) {
            let mut inner = self.inner();
            let mut body = Vec::new();
            let lists = children(case).into_iter();
            for statement in lists
                .filter(|one| one.kind() == "statement_list")
                .flat_map(children)
            {
                if statement.kind() == "fallthrough_statement" {
                    return Err(self.refuse(statement, STEP));
                }
                inner.statement(statement, returns, &mut body)?;
            }
            match case.kind() {
                "default_case" => last = body,
                "expression_case" => {
                    let wanted = case.child_by_field_name("value").map(children);
                    let tests = wanted
                        .unwrap_or_default()
                        .into_iter()
                        .map(|wanted| match value {
                            Some(value) => self
                                .compared(value, "==", wanted)
                                .unwrap_or_else(|| self.unread(wanted)),
                            None => self.test(wanted),
                        });
                    cases.push((tests.reduce(Test::or).unwrap_or(Test::Never), body));
                }
                _ => {}
            }
        }
        // `case A, B:` one after the other, so the last one has the rest inside.
        let all = cases
            .into_iter()
            .rev()
            .fold(last, |rest, (test, body)| vec![Step::If(test, body, rest)]);
        steps.extend(all);
        Ok(())
    }

    /// The characters that pass `for _, r := range s { if … { return … } }`.
    fn every(&self, node: Node<'_>) -> Option<Set> {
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
fn part_list(node: Node<'_>) -> Vec<Node<'_>> {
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

/// The rule in `validate:"required,oneof=new done"`, if the tag has one.
pub fn tag(rules: &[&str], base: &Values, place: &Place) -> Option<Result<Reading, Unreadable>> {
    let is_text = matches!(base, Values::Text(_));
    let empty = || match is_text {
        true => Test::length(&Amounts::one(0)),
        false => Test::number(&Amounts::one(0)),
    };
    let mut has_rule = false;
    let mut all = Test::Always;
    for rule in rules.iter().filter(|rule| **rule != "-") {
        // What comes after `omitempty` is only for values that are not empty.
        let test = rule
            .rsplit(',')
            .fold(Test::Always, |rest, part| match part.trim() {
                "omitempty" | "omitzero" => empty().or(rest),
                "required" => empty().not().and(rest),
                "omitnil" | "" => rest,
                part => {
                    has_rule = true;
                    let what = format!("cannot read the check `{part}`");
                    let place = place.clone();
                    let test = tag_part(part, is_text);
                    let test = test.unwrap_or(Test::Unread(Unreadable { what, place }));
                    test.and(rest)
                }
            });
        all = all.and(test);
    }
    has_rule.then(|| checks::reading(&[Step::Must(all)], (base, base), place))
}

/// One check of the package `validator`.
fn tag_part(part: &str, is_text: bool) -> Option<Test> {
    // `a|b` is one of two checks, and `0x2C` is a comma.
    if part.contains(['|', '\'']) || part.contains("0x") {
        return None;
    }
    let (name, value) = part.split_once('=').unwrap_or((part, ""));
    let sized = |op: &str| {
        let amounts = checks::compared_with(op, value.parse().ok()?)?;
        Some(match is_text {
            true => Test::length(&amounts),
            false => Test::number(&amounts),
        })
    };
    let listed = |words: Vec<&str>| {
        let words = words.into_iter().map(|word| match is_text {
            true => Some(Literal::Text(word.to_owned())),
            false => word.parse().ok().map(Literal::Number),
        });
        Test::listed(&words.collect::<Option<_>>()?)
    };
    match name {
        "min" | "gte" => sized(">="),
        "max" | "lte" => sized("<="),
        "gt" => sized(">"),
        "lt" => sized("<"),
        "len" => sized("=="),
        "eq" => listed(vec![value]),
        "ne" => listed(vec![value]).map(Test::not),
        "oneof" if !value.trim().is_empty() => listed(value.split_whitespace().collect()),
        "alpha" if is_text => Test::go_pattern("^[a-zA-Z]+$"),
        "alphanum" if is_text => Test::go_pattern("^[a-zA-Z0-9]+$"),
        "number" if is_text => Test::go_pattern("^[0-9]+$"),
        "numeric" if is_text => Test::go_pattern(r"^[-+]?[0-9]+(?:\.[0-9]+)?$"),
        "hexadecimal" if is_text => Test::go_pattern("^(0[xX])?[0-9a-fA-F]+$"),
        "startswith" if is_text => Test::part(value, true, false),
        "endswith" if is_text => Test::part(value, false, true),
        "contains" if is_text => Test::part(value, false, false),
        _ => None,
    }
}
