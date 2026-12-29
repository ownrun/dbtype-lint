//! Which tables and columns a statement names, and what they are in the schema.

use std::collections::{BTreeMap, BTreeSet};
use std::ops::ControlFlow;

use sqlparser::ast::{
    Assignment, AssignmentTarget, BinaryOperator, Expr, Ident, InTarget, ObjectName,
    OnConflictAction, OnInsert, Query, Select, SelectItem, SetExpr, Spanned as _, Statement,
    TableFactor, TableObject, Value, Visit as _, Visitor,
};
use sqlparser::tokenizer::Span;

use crate::sql::migrations::{known, last};
use crate::sql::{Schema, key};

/// The tables that a statement names.
#[derive(Default)]
pub(super) struct Scope {
    /// By alias, or by the last part of the name.
    pub(super) tables: BTreeMap<String, BTreeSet<String>>,
    /// Other sources of columns: queries, functions and tables that are not in the files.
    pub(super) has_others: bool,
    pub(super) used: Vec<(Expr, Expr)>,
    /// Columns that are compared with NULL, and where.
    pub(super) nulls: Vec<(Expr, Span)>,
    /// How many of `used` write the value. They come first.
    pub(super) written: usize,
    /// Every column that the statement names. Those that it writes come first.
    pub(super) named: Vec<Expr>,
    pub(super) writes: usize,
    /// Tables that `WITH` makes.
    pub(super) with: BTreeSet<String>,
    /// The names before a column, as in `orders.total`.
    pub(super) owners: Vec<(Ident, Ident)>,
    /// Names that such an owner can have, besides those in `tables`.
    pub(super) sources: BTreeSet<String>,
    /// A source whose name is not known.
    pub(super) is_odd: bool,
    /// All tables, also those in subqueries.
    pub(super) relations: BTreeMap<String, Span>,
    /// Names that `SELECT` gives, as in `count(*) AS total`.
    made: BTreeSet<String>,
}

impl Scope {
    fn add(&mut self, name: &ObjectName, alias: Option<&str>) {
        let name = key(name);
        let last = name.rsplit('.').next().unwrap_or(&name).to_owned();
        let own = alias.map_or(last, str::to_lowercase);
        self.tables.entry(own).or_default().insert(name);
    }

    fn assign(&mut self, all: &[Assignment]) {
        for one in all {
            if let AssignmentTarget::ColumnName(name) = &one.target {
                let parts = name.0.iter().filter_map(|part| part.as_ident().cloned());
                let column = Expr::CompoundIdentifier(parts.collect());
                self.named.push(column.clone());
                self.used.push((column, one.value.clone()));
            }
        }
    }
}

impl Visitor for Scope {
    type Break = ();

    fn pre_visit_statement(&mut self, statement: &Statement) -> ControlFlow<()> {
        // Also an `INSERT` in `WITH`.
        if let Statement::Insert(insert) = statement {
            let own = insert.table_alias.iter().map(|one| one.alias.to_string());
            let row = insert.insert_alias.iter();
            let row = row.map(|one| one.row_alias.to_string());
            let names = own.chain(row).map(|name| name.to_lowercase());
            self.sources.extend(names);
            if let TableObject::TableName(name) = &insert.table {
                self.sources.insert(last(&known(name)).to_owned());
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_query(&mut self, query: &Query) -> ControlFlow<()> {
        self.has_others |= query.with.is_some();
        let tables = query.with.iter().flat_map(|with| &with.cte_tables);
        let names = tables.map(|one| one.alias.name.value.to_lowercase());
        self.with.extend(names);
        ControlFlow::Continue(())
    }

    fn pre_visit_relation(&mut self, name: &ObjectName) -> ControlFlow<()> {
        self.relations.entry(known(name)).or_insert(name.span());
        ControlFlow::Continue(())
    }

    fn pre_visit_select(&mut self, select: &Select) -> ControlFlow<()> {
        let names = select.projection.iter().filter_map(|item| match item {
            SelectItem::ExprWithAlias { alias, .. } => Some(alias.value.to_lowercase()),
            _ => None,
        });
        self.made.extend(names);
        ControlFlow::Continue(())
    }

    fn pre_visit_table_factor(&mut self, table: &TableFactor) -> ControlFlow<()> {
        match table {
            TableFactor::Table {
                name,
                alias,
                args: None,
                ..
            } => self.add(name, alias.as_ref().map(|alias| alias.name.value.as_str())),
            TableFactor::Table { name, alias, .. } => {
                self.has_others = true;
                let own = alias.as_ref().map(|alias| alias.name.value.to_lowercase());
                self.sources
                    .insert(own.unwrap_or_else(|| last(&known(name)).to_owned()));
            }
            TableFactor::Derived { alias, .. } => {
                self.has_others = true;
                let own = alias.iter().map(|alias| alias.name.value.to_lowercase());
                self.sources.extend(own);
            }
            TableFactor::NestedJoin { alias: None, .. } => self.has_others = true,
            _ => {
                self.has_others = true;
                self.is_odd = true;
            }
        }
        ControlFlow::Continue(())
    }

    fn pre_visit_expr(&mut self, expr: &Expr) -> ControlFlow<()> {
        match expr {
            Expr::Identifier(_) | Expr::CompoundIdentifier(_) => {
                self.named.push(expr.clone());
                if let Expr::CompoundIdentifier(parts) = expr
                    && let [owner, column] = &parts[..]
                {
                    self.owners.push((owner.clone(), column.clone()));
                }
            }
            Expr::BinaryOp {
                left,
                op: BinaryOperator::Eq | BinaryOperator::NotEq,
                right,
            } => {
                for (one, other) in [(left, right), (right, left)] {
                    self.used.push(((**one).clone(), (**other).clone()));
                    if let Some(span) = null(other) {
                        self.nulls.push(((**one).clone(), span));
                    }
                }
            }
            Expr::In {
                expr,
                target: InTarget::List(list),
                ..
            } => {
                let pairs = list.iter().map(|one| ((**expr).clone(), one.clone()));
                self.used.extend(pairs);
            }
            // pg_dump writes IN like this.
            Expr::AnyOp {
                left,
                compare_op: BinaryOperator::Eq,
                right,
                ..
            }
            | Expr::AllOp {
                left,
                compare_op: BinaryOperator::NotEq,
                right,
            } => {
                let mut list = &**right;
                while let Expr::Cast { expr, .. } | Expr::Nested(expr) = list {
                    list = expr;
                }
                if let Expr::Array(list) = list {
                    let pairs = list.elem.iter().map(|one| ((**left).clone(), one.clone()));
                    self.used.extend(pairs);
                }
            }
            Expr::Case {
                operand: Some(operand),
                conditions,
                ..
            } => {
                let pairs = conditions.iter();
                let pairs = pairs.map(|one| ((**operand).clone(), one.condition.clone()));
                self.used.extend(pairs);
            }
            _ => {}
        }
        ControlFlow::Continue(())
    }
}

pub(super) fn scope(statement: &Statement) -> Scope {
    let mut scope = Scope::default();
    match statement {
        Statement::Insert(insert) => {
            let TableObject::TableName(table) = &insert.table else {
                return scope;
            };
            scope.add(table, None);
            scope.assign(&insert.assignments);
            match &insert.on {
                Some(OnInsert::DuplicateKeyUpdate(all)) => scope.assign(all),
                Some(OnInsert::OnConflict(conflict)) => {
                    if let OnConflictAction::DoUpdate(update) = &conflict.action {
                        scope.assign(&update.assignments);
                    }
                }
                _ => {}
            }
            let table = table.0.last().and_then(|part| part.as_ident());
            let columns = insert.columns.iter().filter_map(|column| {
                let column = column.0.last()?.as_ident()?;
                Some(Expr::CompoundIdentifier(vec![
                    table?.clone(),
                    column.clone(),
                ]))
            });
            scope.named.extend(columns);
            let source = insert.source.as_ref().map(|query| &*query.body);
            if let Some(SetExpr::Values(rows)) = source {
                for row in &rows.rows {
                    let pairs = insert.columns.iter().zip(row.content.iter());
                    let pairs = pairs.filter_map(|(column, value)| {
                        let column = column.0.last()?.as_ident()?;
                        Some((Expr::Identifier(column.clone()), value.clone()))
                    });
                    scope.used.extend(pairs);
                }
            }
        }
        Statement::Update(update) => scope.assign(&update.assignments),
        _ => {}
    }
    scope.written = scope.used.len();
    scope.writes = scope.named.len();
    let _ = statement.visit(&mut scope);
    scope
}

pub(super) fn null(expr: &Expr) -> Option<Span> {
    match expr {
        Expr::Cast { expr, .. } | Expr::Nested(expr) => null(expr),
        Expr::Value(value) if value.value == Value::Null => Some(value.span),
        _ => None,
    }
}

/// The table in the schema, if it is only one.
pub(super) fn table_of<'a>(schema: &'a Schema, table: &str) -> Option<&'a String> {
    let mut all = schema.tables.keys().filter(|name| {
        *name == table
            || name.rsplit('.').next() == Some(table)
            || table.strip_prefix("public.") == Some(name)
    });
    let first = all.next()?;
    all.next().is_none().then_some(first)
}

/// The tables that a name can be about, and the name of the column. Nothing if it is no column.
pub(super) fn tables_of<'a>(
    scope: &'a Scope,
    sql: &str,
    expr: &Expr,
) -> Option<(Vec<&'a String>, Ident)> {
    /// Every table has them.
    const HIDDEN: &[&str] = &[
        "ctid", "xmin", "xmax", "cmin", "cmax", "tableoid", "oid", "rowid", "_rowid_",
    ];
    /// They are no columns.
    const OTHER: &[&str] = &[
        "default",
        "user",
        "true",
        "false",
        "null",
        "case",
        "not",
        "microsecond",
        "second",
        "minute",
        "hour",
        "day",
        "week",
        "month",
        "quarter",
        "year",
    ];
    let parts = match expr {
        Expr::Identifier(one) => std::slice::from_ref(one),
        Expr::CompoundIdentifier(parts) => &parts[..],
        _ => return None,
    };
    let (column, owner) = parts.split_last()?;
    let name = column.value.to_lowercase();
    // `$1` and `:name` are parameters.
    let is_name = name.starts_with(|c: char| c.is_alphabetic() || c == '_');
    if !is_name || HIDDEN.contains(&name.as_str()) {
        return None;
    }
    if let Some(owner) = owner.last() {
        // `(address).city`, `NEW.status` and others are not in it.
        let tables = scope.tables.get(&owner.value.to_lowercase())?;
        return Some((tables.iter().collect(), column.clone()));
    }
    // A parameter such as `@name`, the name of an argument, or a whole row.
    let is_other = OTHER.contains(&name.as_str())
        || scope.made.contains(&name)
        || scope.tables.contains_key(&name)
        || sql.contains(&format!("@{}", column.value))
        || sql.contains(&format!("{} =>", column.value));
    (!is_other).then(|| (scope.tables.values().flatten().collect(), column.clone()))
}

/// The column in the schema. Nothing if it could be another one.
pub(super) fn column_of(schema: &Schema, scope: &Scope, expr: &Expr) -> Option<String> {
    let known = |table: &str| table_of(schema, table);
    let parts = match expr {
        Expr::Nested(inner) => return column_of(schema, scope, inner),
        Expr::Identifier(one) => std::slice::from_ref(one),
        Expr::CompoundIdentifier(parts) => &parts[..],
        _ => return None,
    };
    let (column, owner) = parts.split_last()?;
    let column = column.value.to_lowercase();
    if let Some(owner) = owner.last() {
        let tables = scope.tables.get(&owner.value.to_lowercase())?;
        let [table] = tables.iter().collect::<Vec<_>>()[..] else {
            return None;
        };
        let name = format!("{}.{column}", known(table)?);
        return (!scope.has_others && schema.items.contains_key(&name)).then_some(name);
    }
    let tables: BTreeSet<_> = scope.tables.values().flatten().collect();
    let tables: Vec<_> = tables
        .into_iter()
        .map(|table| known(table))
        .collect::<Option<_>>()?;
    let is_clear = !scope.has_others && tables.iter().all(|table| schema.tables[*table]);
    let names = tables.iter().map(|table| format!("{table}.{column}"));
    let names: Vec<_> = names
        .filter(|name| schema.items.contains_key(name))
        .collect();
    match &names[..] {
        [only] if is_clear => Some(only.clone()),
        _ => None,
    }
}
