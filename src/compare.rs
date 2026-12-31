//! Compare the values of SQL types and columns with those of the types in the code.

use crate::known::KnownLine;
use crate::report::{Finding, Kind, Place, Unreadable};
use crate::rust::{Field, Held};
use crate::sql::migrations::last;
use crate::stored::is_shared;
use crate::values::amount::Amounts;
use crate::values::rule::{Rule, TooLarge};
use crate::{Partly, Values, rust, sql};

/// The name without schema, separators and capitals. `context.space_name` and `SpaceName` are equal.
pub(super) fn plain(name: &str) -> String {
    last(name)
        .chars()
        .filter(|c| c.is_alphanumeric())
        .flat_map(char::to_lowercase)
        .collect()
}

/// Whether the code can mean this table. `auth.users` is not `public.users`.
pub(super) fn is_table(own: &str, sql: &str) -> bool {
    let schemas = own.rsplit_once('.').zip(sql.rsplit_once('.'));
    plain(own) == plain(sql)
        && schemas.is_none_or(|((one, _), (other, _))| plain(one) == plain(other))
}

/// The usual Rust name for an SQL type, for messages.
fn rust_name(name: &str) -> String {
    last(name)
        .split('_')
        .flat_map(|word| {
            let mut chars = word.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase());
            first.into_iter().chain(chars)
        })
        .collect()
}

fn not_checked(title: String, err: Unreadable) -> Finding {
    Finding {
        kind: Kind::NotChecked,
        rule: None,
        title,
        places: vec![(err.place, err.what)],
        notes: Vec::new(),
    }
}

#[derive(Debug, Default)]
pub(super) struct Pairs {
    /// The name of the language.
    pub(super) code: &'static str,
    pub(super) matches: Vec<(String, String)>,
    pub(super) partly: Vec<Partly>,
    pub(super) findings: Vec<Finding>,
}

impl Pairs {
    /// What was found out about a single pair.
    fn answer(&self) -> (usize, usize, Option<Kind>) {
        let kind = self.findings.first().map(|finding| finding.kind);
        (self.matches.len(), self.partly.len(), kind)
    }

    /// Compare one SQL type with all Rust types of the same name.
    pub(super) fn compare(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        name: &str,
        item: &sql::Item,
    ) {
        let partners: Vec<_> = source
            .types
            .iter()
            .filter(|ty| !ty.is_row() && ty.is_called(name))
            .collect();
        if partners.is_empty() && !schema.is_known(item) {
            return;
        }
        let sql_values = match schema.values(item) {
            Ok(values) => values,
            Err(err) => {
                let title = format!("cannot read the rule of the SQL type {name}");
                return self.findings.push(not_checked(title, err));
            }
        };
        if partners.is_empty() {
            self.findings
                .extend(missing(schema, name, item, &sql_values, self.code));
        }
        partners.into_iter().for_each(|ty| {
            let title = format!("cannot read the rule of the {} type {}", self.code, ty.name);
            match source.values_beside(ty, &sql_values) {
                // `type Method int` with a `String()` is never read from a text by itself.
                Ok(rust::Reading {
                    values: Values::Number(_),
                    ..
                }) if self.code == "Go" && matches!(sql_values, Values::Text(_)) => {
                    let what = "SQL holds a text, and code must turn this number into it";
                    let err = Unreadable {
                        what: what.to_owned(),
                        place: ty.place.clone(),
                    };
                    self.findings.push(not_checked(title, err));
                }
                Ok(reading) => {
                    let reading = without_line_end(schema, item, reading, self.code, false);
                    self.compare_pair((name, item), &sql_values, ty, reading);
                }
                Err(err) => self.findings.push(not_checked(title, err)),
            }
        });
    }

    fn compare_pair(
        &mut self,
        named: (&str, &sql::Item),
        sql_values: &Values,
        ty: &rust::RustType,
        reading: rust::Reading,
    ) {
        if self.compare_values(named, sql_values, ty, reading) == Err(TooLarge) {
            let (name, item) = named;
            let title = format!("cannot compare {name} and {}", ty.name);
            let what = "together with SQL, this rule is too large to compare".to_owned();
            let place = ty.place.clone();
            let mut finding = not_checked(title, Unreadable { what, place });
            finding
                .places
                .push((item.place.clone(), label(item).to_owned()));
            self.findings.push(finding);
        }
    }

    fn compare_values(
        &mut self,
        (name, item): (&str, &sql::Item),
        sql_values: &Values,
        ty: &rust::RustType,
        reading: rust::Reading,
    ) -> Result<(), TooLarge> {
        let label = label(item);
        let differ = |notes: Vec<String>| Finding {
            kind: Kind::Differ,
            rule: None,
            title: format!("{name} and {} accept different values", ty.name),
            places: vec![
                (item.place.clone(), label.to_owned()),
                (ty.place.clone(), format!("the {} type", self.code)),
            ],
            notes,
        };
        // Go accepts other values too, so only its constants can be wrong.
        if ty.is_open() && !sql_values.is_short_list() {
            let Some(example) = sql_values.beyond_missing(&reading.values)? else {
                self.partly.push(Partly {
                    sql: name.to_owned(),
                    rust: ty.name.clone(),
                    unread: Unreadable {
                        what: match self.code {
                            "Python" => "Django does not hold a field to its `choices`".to_owned(),
                            _ => "code can make other values than the constants".to_owned(),
                        },
                        place: ty.place.clone(),
                    },
                });
                return Ok(());
            };
            let note = format!("example: only {} accepts {example}", self.code);
            self.findings.push(differ(vec![note]));
            return Ok(());
        }
        // Types keep the older answer, which is only that they are not checked.
        let ascii = reading.ascii.filter(|_| !item.is_type);
        let is_same_in_ascii = ascii.is_some();
        if let Some(rust) = ascii {
            let mut notes = sql_values
                .and(&Values::ascii())
                .differences(&rust, self.code)?;
            if !notes.is_empty() {
                let what = match self.code {
                    "TypeScript" | "Java" | "Kotlin" => "an emoji twice",
                    _ => "bytes",
                };
                let code = self.code;
                notes.push(format!(
                    "{code} counts {what}, so this is only about ASCII texts"
                ));
                self.findings.push(differ(notes));
                return Ok(());
            }
        }
        if let Some(unread) = reading.unread {
            let Some(example) = sql_values.beyond_missing(&reading.values)? else {
                self.partly.push(Partly {
                    sql: name.to_owned(),
                    rust: ty.name.clone(),
                    unread,
                });
                return Ok(());
            };
            let title = format!("cannot read the rule of the {} type {}", self.code, ty.name);
            let mut finding = not_checked(title, unread);
            finding.places.push((item.place.clone(), label.to_owned()));
            finding.notes.push(match is_same_in_ascii {
                true => "both accept the same ASCII texts".to_owned(),
                false => format!(
                    "SQL refuses {example}, and no step that can be read refuses it in {}",
                    self.code
                ),
            });
            self.findings.push(finding);
            return Ok(());
        }
        let notes = sql_values.differences(&reading.values, self.code)?;
        if notes.is_empty() {
            self.matches.push((name.to_owned(), ty.name.clone()));
        } else {
            self.findings.push(differ(notes));
        }
        Ok(())
    }

    /// Compare a column that has a rule of its own with the type of the field that holds it. The
    /// result is what is left to say about the column if there is nothing to compare.
    pub(super) fn compare_column(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        name: &str,
        unnamed: Finding,
    ) -> Option<Finding> {
        let item = schema.items.get(name)?;
        let (table, column) = name.rsplit_once('.')?;
        let fields = source.fields(table, column);
        let Some(first) = fields.first() else {
            // Structs with another name are not followed.
            let why = match source.rows_of(table).next() {
                Some(row) => format!("the linter found no field for it in {}", row.name),
                None => format!("the linter found no {} type for its table", self.code),
            };
            return Some(because(unnamed, &why));
        };
        if !item.has_rule() {
            return Some(without_rule(source, &fields, unnamed));
        }
        let places = || {
            let labels = fields.iter().map(|field| match field.held {
                Held::Type(ty) => format!("{} holds {}", field.name, ty.name),
                Held::Plain => format!("{} has a type without a rule", field.name),
                Held::Bool => format!("{} is a bool", field.name),
                Held::Unclear(why) => why.to_owned(),
            });
            fields.iter().map(|field| field.place.clone()).zip(labels)
        };
        let refuse = |why: &str| Some(refused(name, item, why, places().collect()));
        let is_same = |field: &Field<'_>| match (field.held, first.held) {
            (Held::Type(one), Held::Type(other)) => std::ptr::eq(one, other),
            (Held::Plain, Held::Plain) | (Held::Bool, Held::Bool) => true,
            _ => false,
        };
        if fields.len() > 1 && !fields.iter().all(is_same) {
            return refuse("several structs could hold it, and they do not agree");
        }
        let ty = match first.held {
            Held::Type(ty) => ty,
            // MySQL and SQLite store a bool as 0 or 1.
            Held::Bool
                if !schema.database.is_postgres()
                    && matches!(schema.values(item), Ok(Values::Number(amounts))
                        if amounts == Amounts::new([(0, 1)])) =>
            {
                self.matches.push((name.to_owned(), "bool".to_owned()));
                return None;
            }
            Held::Unclear(_) | Held::Bool => return refuse("the type of its field is unclear"),
            Held::Plain => {
                return Some(Finding {
                    places: unnamed.places.into_iter().chain(places()).collect(),
                    ..unnamed
                });
            }
        };
        // Such as `old.users` next to `app.users`.
        let is_shared = schema.items.keys().any(|other| {
            other.rsplit_once('.').is_some_and(|(other, name)| {
                let others = || source.fields(other, column);
                name == column
                    && other != table
                    && (!first.names_table || plain(other) == plain(table))
                    && others().iter().any(|other| other.place == first.place)
            })
        });
        if is_shared {
            return refuse("its struct could belong to several tables");
        }
        self.compare_held(schema, source, (name, item), ty, places().collect())
    }

    /// Compare a column that no field leads to a type with the one that has a fitting name. That is
    /// a guess, so a difference is only a `maybe`, and what cannot be compared says nothing.
    pub(super) fn guess(&self, schema: &sql::Schema, source: &rust::Crate, name: &str) -> Self {
        let mut own = Self {
            code: self.code,
            ..Self::default()
        };
        let guess = || {
            let item = schema.items.get(name).filter(|item| item.has_rule())?;
            let (table, column) = name.rsplit_once('.')?;
            let tables: Vec<_> = schema.tables.keys().map(String::as_str).collect();
            let ty = source.named_after(&tables, table, column)?;
            (!is_shared(schema, name)).then_some((item, ty))
        };
        let Some((item, ty)) = guess() else {
            return own;
        };
        own.compare_held(schema, source, (name, item), ty, Vec::new());
        for one in &mut own.findings {
            one.kind = Kind::Maybe;
            one.rule = Some("guessed-type");
            one.notes.push(format!(
                "only their names fit, so a line `{name} = {}` in the file for `--known` makes it certain",
                ty.name
            ));
        }
        own
    }

    /// Compare a column or an SQL type with the Rust type that its line in the list names.
    pub(super) fn compare_link(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        line: &KnownLine,
    ) {
        let name = &line.column;
        let (Some(item), Some(ty)) = (schema.items.get(name), &line.ty) else {
            return;
        };
        let places = vec![(line.place.clone(), "this line names the type".to_owned())];
        let finding = match source.named(ty) {
            Ok(ty) => self.compare_held(schema, source, (name, item), ty, places),
            Err(why) => Some(refused(name, item, &why, places)),
        };
        self.findings.extend(finding);
    }

    /// Compare a column with the type that holds it. The places show why it is this type. The result
    /// is why they cannot be compared.
    fn compare_held(
        &mut self,
        schema: &sql::Schema,
        source: &rust::Crate,
        (name, item): (&str, &sql::Item),
        ty: &rust::RustType,
        places: Vec<(Place, String)>,
    ) -> Option<Finding> {
        let sql_values = match schema.values(item) {
            Ok(values) => values,
            Err(err) => {
                let title = format!("cannot compare {name}: cannot read its rule");
                return Some(not_checked(title, err));
            }
        };
        let unread = format!("cannot compare {name}: cannot read the rule of {}", ty.name);
        let reading = match source.values_beside(ty, &sql_values) {
            Ok(reading) => reading,
            Err(err) => {
                let mut finding = not_checked(unread, err);
                finding
                    .places
                    .push((item.place.clone(), label(item).to_owned()));
                finding.places.extend(places);
                return Some(finding);
            }
        };
        if sql_values.kind() != reading.values.kind() {
            // Other code turns one into the other.
            let why = sql_values
                .differences(&reading.values, self.code)
                .unwrap_or_default()
                .join(", ");
            return Some(refused(name, item, &why, places));
        }
        let collation = item.stored();
        let is_same = |sql: &Values| sql.differences(&reading.values, self.code) == Ok(Vec::new());
        let was_same = !collation.ignores_capitals || is_same(&sql_values);
        let (exact, loose) = collation.spelled_like(&reading.values, sql_values);
        if reading.unread.is_none() && !was_same && is_same(&exact) {
            let why = "only the capitals differ, and the database ignores them";
            return Some(refused(name, item, why, places));
        }
        let compared = |values: &Values, is_loose: bool| {
            let mut own = Self {
                code: self.code,
                ..Self::default()
            };
            let reading = without_line_end(schema, item, reading.clone(), self.code, is_loose);
            own.compare_pair((name, item), values, ty, reading);
            own
        };
        let mut own = compared(&exact, false);
        if loose != exact {
            let other = compared(&loose, true);
            if other.answer() != own.answer() {
                let why = "only letters such as `é` differ, and the database can ignore that";
                return Some(refused(name, item, why, places));
            }
            own = other;
        }
        own.findings
            .iter_mut()
            .for_each(|finding| finding.places.extend(places.iter().cloned()));
        self.matches.append(&mut own.matches);
        self.partly.append(&mut own.partly);
        let (refused, found) = own
            .findings
            .into_iter()
            .partition::<Vec<_>, _>(|finding| finding.kind == Kind::NotChecked);
        self.findings.extend(found);
        refused.into_iter().next().map(|finding| Finding {
            title: unread,
            ..finding
        })
    }
}

/// If SQL only accepts more because of a line end after the text, the rules are partly the same.
fn without_line_end(
    schema: &sql::Schema,
    item: &sql::Item,
    mut reading: rust::Reading,
    code: &str,
    is_loose: bool,
) -> rust::Reading {
    let Some((strict, why)) = schema.values_without_line_end(item) else {
        return reading;
    };
    let (exact, loose) = item.stored().spelled_like(&reading.values, strict);
    let strict = if is_loose { loose } else { exact };
    if reading.unread.is_none() && strict.differences(&reading.values, code) == Ok(Vec::new()) {
        reading.unread = Some(why);
    }
    let strict = strict.and(&Values::ascii());
    reading.ascii = reading
        .ascii
        .filter(|ascii| strict.differences(ascii, code) != Ok(Vec::new()));
    reading
}

/// Say what the code has for a column without a rule.
fn without_rule(source: &rust::Crate, fields: &[Field<'_>], mut unnamed: Finding) -> Finding {
    let types = fields.iter().filter_map(|field| match field.held {
        Held::Type(ty) => Some((field, ty)),
        _ => None,
    });
    if let Some((field, ty)) = types.into_iter().next() {
        let any = Values::Text(Rule::any());
        let what = match source.values_beside(ty, &any) {
            Ok(one) if one.values != any && ty.is_open() => "which names values",
            Ok(one) if one.values != any => "which has a rule",
            Ok(one) if one.unread.is_none() => "which takes any text too",
            _ => "whose rule is not clear",
        };
        let label = format!("{} holds {}, {what}", field.name, ty.name);
        unnamed.places.push((field.place.clone(), label));
        return unnamed;
    }
    let Some(first) = fields.first() else {
        return unnamed;
    };
    let why = match first.held {
        Held::Unclear(_) => format!("the type of {} is unclear", first.name),
        _ => format!("the linter found no rule for {}", first.name),
    };
    because(unnamed, &why)
}

/// Say why there is nothing to compare the column with.
fn because(mut unnamed: Finding, why: &str) -> Finding {
    if let Some((_, label)) = unnamed.places.first_mut() {
        *label = format!("{label}, and {why}");
    }
    unnamed
}

pub(super) const fn label(item: &sql::Item) -> &'static str {
    if item.is_type {
        "the SQL type"
    } else {
        "the SQL column"
    }
}

fn refused(name: &str, item: &sql::Item, why: &str, places: Vec<(Place, String)>) -> Finding {
    let place = (item.place.clone(), label(item).to_owned());
    Finding {
        kind: Kind::NotChecked,
        rule: None,
        title: format!("cannot compare {name}: {why}"),
        places: std::iter::once(place).chain(places).collect(),
        notes: Vec::new(),
    }
}

/// A finding for an SQL type without a Rust type, if it needs one.
fn missing(
    schema: &sql::Schema,
    name: &str,
    item: &sql::Item,
    values: &Values,
    code: &str,
) -> Option<Finding> {
    // A type without a rule is for free text. One that only others build on is not used itself.
    let is_free = match values {
        Values::Text(_) => !values.is_limited(),
        // The built-in type is the only limit.
        _ => item.checks.is_empty() && schema.base(item).is_none(),
    };
    let is_base = schema
        .items
        .values()
        .any(|other| other.is_type && schema.base(other) == Some(name));
    (!is_free && !is_base).then(|| Finding {
        kind: Kind::Missing,
        rule: None,
        title: format!("the SQL type {name} has no {code} type"),
        places: vec![(
            item.place.clone(),
            format!("there is no {code} type {}", rust_name(name)),
        )],
        notes: Vec::new(),
    })
}
