//! Apply one statement about a table or a type.

use std::path::Path;
use std::sync::Arc;

use sqlparser::ast::{
    AlterTableOperation, ObjectType, RenameTableNameKind, Statement, TableConstraint,
    UserDefinedTypeRepresentation,
};
use sqlparser::keywords::Keyword;
use sqlparser::tokenizer::{Token, TokenWithSpan};

use crate::sql::database::{is_word, keyword, parts};
use crate::sql::key;
use crate::sql::migrations::table::{
    Body, Constraint, Failure, NOT_CREATED, plain_type, type_name,
};
use crate::sql::migrations::words::{attached, can_change, condition, head_length, name_of};
use crate::sql::migrations::{Migrations, find, known, last};

impl Migrations {
    /// Apply a statement about a table or a type. An error has the name of what stays unclear.
    pub(super) fn change(
        &mut self,
        path: &Arc<Path>,
        tokens: &[TokenWithSpan],
        replaces: bool,
    ) -> Result<(), (String, Failure)> {
        let mut tokens: Vec<_> = tokens
            .iter()
            .filter(|token| !matches!(token.token, Token::Whitespace(_)))
            .cloned()
            .collect();
        if let Some((whole, part)) = attached(&tokens) {
            let table = |name: &str| self.tables.get_key_value(&find(&self.tables, name)?);
            if let (Some((other, whole)), Some((name, part))) = (table(&whole), table(&part))
                && name != other
                && part.repeats(whole)
            {
                let name = name.clone();
                self.tables.remove(&name);
                self.ignored.insert(name);
            }
            return Ok(());
        }
        let is_alter = tokens.first().and_then(keyword) == Some(Keyword::ALTER);
        let is_domain = tokens.get(1).and_then(keyword) == Some(Keyword::DOMAIN);
        if is_alter && is_domain {
            // The parser does not know it. Its changes look like those of a table.
            tokens[1].token = Token::make_keyword("TABLE");
            let at = head_length(&tokens);
            let word = |at: usize| tokens.get(at).and_then(keyword);
            // `SET DEFAULT 'a'` is about the value, as it is after `ALTER COLUMN x`.
            if matches!(word(at), Some(Keyword::SET | Keyword::DROP))
                && matches!(word(at + 1), Some(Keyword::DEFAULT | Keyword::NOT))
            {
                let words = [
                    Token::make_keyword("ALTER"),
                    Token::make_keyword("COLUMN"),
                    Token::make_word("value", None),
                ];
                let span = tokens[at].span;
                tokens.splice(at..at, words.map(|token| TokenWithSpan::new(token, span)));
            }
        }
        if is_alter && self.database.is_mysql() {
            let length = head_length(&tokens);
            if let Some(at) = condition(&tokens[length.min(tokens.len())..]) {
                let all = parts(&tokens);
                if let [first, others @ ..] = &all[..]
                    && !others.is_empty()
                {
                    self.change(path, first, replaces)?;
                    return others.iter().try_for_each(|part| {
                        self.change(path, &[&first[..length], part].concat(), replaces)
                    });
                }
                let at = length + at;
                let is_not = is_word(&tokens[at + 1], "NOT");
                let end = at + if is_not { 3 } else { 2 };
                let own = match tokens.get(end).map(|token| &token.token) {
                    Some(Token::Word(word)) => word.value.to_lowercase(),
                    _ => String::new(),
                };
                let table = find(&self.tables, &name_of(&tokens));
                let table = table.and_then(|name| self.tables.get(&name));
                let is_there = table.is_some_and(|table| {
                    let mut names = table.columns.iter().map(|column| &column.name);
                    let mut rules = table.constraints.iter().map(|rule| &rule.name);
                    names.any(|name| *name == own) || rules.any(|name| *name == own)
                });
                if is_there == is_not {
                    return Ok(());
                }
                tokens.drain(at..end);
            }
        }
        let statement = match self.database.parse(&tokens) {
            Ok(statement) => statement,
            Err(err) => {
                let name = name_of(&tokens);
                if is_alter {
                    let all = parts(&tokens);
                    // The parser can know the other changes.
                    if let [first, others @ ..] = &all[..]
                        && !others.is_empty()
                    {
                        let length = head_length(first);
                        self.change(path, first, replaces)?;
                        return others.iter().try_for_each(|part| {
                            self.change(path, &[&first[..length], part].concat(), replaces)
                        });
                    }
                    if !can_change(&tokens[head_length(&tokens)..]) {
                        return Ok(());
                    }
                }
                if !is_alter {
                    self.ignored.insert(name.clone());
                }
                return Err((name, Failure::Unclear(err.to_string())));
            }
        };
        self.apply(path, statement, is_domain, replaces)
    }

    /// Apply what the parser read. A change of a domain looks like one of a table.
    fn apply(
        &mut self,
        path: &Arc<Path>,
        statement: Statement,
        is_domain: bool,
        replaces: bool,
    ) -> Result<(), (String, Failure)> {
        match statement {
            Statement::CreateTable(table) => {
                let name = known(&table.name);
                let result = self.create_table(path, &name, &table, replaces);
                result.map_err(|why| (name, why))
            }
            Statement::CreateType {
                name,
                representation: Some(UserDefinedTypeRepresentation::Enum { labels }),
            } => {
                let words = labels.into_iter().map(|label| label.value).collect();
                self.create_type(path, &name, Body::Enum(words), &[], replaces)
            }
            Statement::CreateDomain(domain) => {
                let base = Box::new(plain_type(&domain.data_type));
                let body = Body::Domain(base, domain.default.clone().map(Box::new));
                self.create_type(path, &domain.name, body, &domain.constraints, replaces)
            }
            Statement::RenameTable(renames) => renames.iter().try_for_each(|rename| {
                let old = known(&rename.old_name);
                let table_name = RenameTableNameKind::To(rename.new_name.clone());
                let operation = AlterTableOperation::RenameTable { table_name };
                let result = self.alter_table(path, &old, &operation, false);
                result.map(|_| ()).map_err(|why| (old, why))
            }),
            Statement::AlterType(alter) => {
                let name = known(&alter.name);
                self.alter_type(&name, alter.operation)
                    .map_err(|why| (name, why))
            }
            Statement::AlterTable(alter) => {
                let name = known(&alter.name);
                let result =
                    alter
                        .operations
                        .iter()
                        .try_fold(name.clone(), |current, operation| {
                            if is_domain {
                                self.alter_domain(path, &current, operation)
                            } else {
                                self.alter_table(path, &current, operation, alter.if_exists)
                            }
                        });
                result.map(|_| ()).map_err(|why| (name, why))
            }
            Statement::Drop {
                object_type,
                names,
                cascade,
                ..
            } => names.iter().try_for_each(|name| {
                let is_table = object_type == ObjectType::Table;
                self.drop_item(&known(name), is_table, cascade)
            }),
            Statement::DropDomain(domain) => {
                self.drop_item(&known(&domain.name), false, domain.drop_behavior.is_some())
            }
            // Such as a type with several fields, which has no rule.
            _ => Ok(()),
        }
    }

    fn drop_item(
        &mut self,
        name: &str,
        is_table: bool,
        cascade: bool,
    ) -> Result<(), (String, Failure)> {
        if self.ignored.remove(name) {
            return Ok(());
        }
        let (found, is_similar) = if is_table {
            let mut keys = self.tables.keys();
            (
                find(&self.tables, name),
                keys.any(|key| last(key) == last(name)),
            )
        } else {
            let mut keys = self.types.keys();
            (
                find(&self.types, name),
                keys.any(|key| last(key) == last(name)),
            )
        };
        let Some(found) = found else {
            // `old.users` can be `users`, if a migration sets where names go.
            return if is_similar {
                Err((name.to_owned(), NOT_CREATED.into()))
            } else {
                Ok(())
            };
        };
        if is_table {
            self.tables.remove(&found);
            let is_to_it = |rule: &Constraint| match &rule.rule {
                TableConstraint::ForeignKey(key) => known(&key.foreign_table) == found,
                _ => false,
            };
            self.tables
                .values_mut()
                .for_each(|table| table.constraints.retain(|rule| !is_to_it(rule)));
            return Ok(());
        }
        if cascade {
            let types = self.types.clone();
            self.tables.values_mut().for_each(|table| {
                table.columns.retain_mut(|column| {
                    let ty = type_name(&mut column.data_type).map(|name| key(name));
                    ty.and_then(|ty| find(&types, &ty)).as_ref() != Some(&found)
                });
            });
        }
        self.types.remove(&found);
        Ok(())
    }
}
