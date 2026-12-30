//! Collect the types, functions, constants and macros of a crate.

use std::cell::RefCell;
use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use proc_macro2::{Delimiter, Group, Span, TokenStream, TokenTree};
use quote::ToTokens;
use syn::spanned::Spanned as _;
use syn::{Expr, ImplItem, Item, ItemStruct, Path as SynPath, Type, UseTree, Visibility};

use super::attributes::{NAMED, READ, found, metas, options};
use super::embedded::{OWN, Tables};
use super::model::{Definition, FilePath, Function, RustType};
use super::syntax::{flat, is_test, last_segment, place};
use crate::code::Language;
use crate::report::{Finding, Kind};

/// The source of a crate.
#[derive(Debug, Default)]
pub struct Crate {
    pub types: Vec<RustType>,
    /// By type, or an empty name for free functions, and by name.
    pub(super) functions: BTreeMap<(String, String), Vec<Function>>,
    pub(super) constants: BTreeMap<(String, String), Vec<(FilePath, Expr)>>,
    macros: BTreeMap<String, (Vec<String>, TokenStream)>,
    /// Macros can be used before the file that defines them is read.
    calls: Vec<(FilePath, SynPath, TokenStream)>,
    pub findings: Vec<Finding>,
    pub language: Language,
    pub ignores_sea_orm: bool,
    /// The columns in `COALESCE(name, '')` and `IFNULL(name, '')` anywhere in the code.
    pub replaced: BTreeSet<String>,
    pub tables: Tables,
    /// The names from other files of the crate, by file. `*` is for all names of a module.
    pub(super) brought: BTreeSet<(FilePath, String)>,
    /// The structs for the rows of a table, by its name and the number of types when it was asked.
    pub(super) rows: RefCell<BTreeMap<(String, usize), Vec<usize>>>,
}

/// The one in the same file, or the only one. Nothing if several could be meant.
pub(super) fn one<'a, T, S: ToTokens + 'a>(
    found: &'a [T],
    path: &FilePath,
    parts: impl Fn(&'a T) -> (&'a FilePath, &'a S),
) -> Option<&'a T> {
    let near: Vec<_> = found.iter().filter(|one| parts(one).0 == path).collect();
    let all: Vec<_> = if near.is_empty() {
        found.iter().collect()
    } else {
        near
    };
    let text = |one: &'a T| parts(one).1.to_token_stream().to_string();
    let first = *all.first()?;
    all.iter()
        .skip(1)
        .all(|other| text(other) == text(first))
        .then_some(first)
}

impl Crate {
    pub fn read(&mut self, path: &FilePath, text: &str) {
        match syn::parse_file(text) {
            Ok(file) => self.read_items(path, file.items),
            Err(err) => self.findings.push(Finding {
                kind: Kind::NotChecked,
                rule: None,
                title: "cannot read this Rust file".to_owned(),
                places: vec![(place(path, err.span()), err.to_string())],
                notes: Vec::new(),
            }),
        }
    }

    /// Read what simple macros of the crate produce. Call this after the last file.
    pub fn expand_macros(&mut self) {
        std::mem::take(&mut self.calls)
            .into_iter()
            .for_each(|(path, name, arguments)| {
                let Some((parameters, body)) = self.macros.get(&last_segment(&name)) else {
                    return;
                };
                let values = split_commas(arguments);
                if values.len() != parameters.len() {
                    return;
                }
                let values: BTreeMap<_, _> = parameters.iter().cloned().zip(values).collect();
                // The macro can be in another file, so show the place where it is used.
                let made = substitute(body.clone(), &values, name.span());
                if let Ok(file) = syn::parse2::<syn::File>(made) {
                    self.read_items(&path, file.items);
                }
            });
    }

    /// The names that `use crate::models::{Audit, Meta}` brings into a file.
    fn add_names(&mut self, path: &FilePath, tree: &UseTree) {
        let name = match tree {
            UseTree::Path(inner) => return self.add_names(path, &inner.tree),
            UseTree::Group(all) => {
                return all.items.iter().for_each(|one| self.add_names(path, one));
            }
            UseTree::Name(name) => name.ident.to_string(),
            UseTree::Glob(_) => "*".to_owned(),
            // The file has another name for it.
            UseTree::Rename(_) => return,
        };
        self.brought.insert((Arc::clone(path), name));
    }

    fn read_items(&mut self, path: &FilePath, items: Vec<Item>) {
        items.into_iter().for_each(|item| match item {
            Item::Mod(module) if !is_test(&module.attrs) => {
                let (_, items) = module.content.unwrap_or_default();
                self.read_items(path, items);
            }
            Item::Struct(item) => {
                let name = item.ident.clone();
                self.read_validated(path, &item);
                self.read_type(path, &name, Definition::Struct(item));
            }
            Item::Enum(item) => {
                let name = item.ident.clone();
                self.read_type(path, &name, Definition::Enum(item));
            }
            Item::Fn(item) if !is_test(&item.attrs) => {
                let function = Function {
                    is_public: false,
                    signature: item.sig,
                    block: *item.block,
                    path: Arc::clone(path),
                };
                let name = function.signature.ident.to_string();
                self.add_function(String::new(), name, function);
            }
            Item::Use(item) => {
                if let UseTree::Path(tree) = item.tree
                    && OWN.contains(&tree.ident.to_string().as_str())
                {
                    self.add_names(path, &tree.tree);
                }
            }
            Item::Const(item) if !is_test(&item.attrs) => {
                self.add_constant(path, String::new(), &item.ident, *item.expr);
            }
            // A pattern in a `LazyLock`.
            Item::Static(item) if !is_test(&item.attrs) => {
                self.add_constant(path, String::new(), &item.ident, *item.expr);
            }
            Item::Impl(item) if !is_test(&item.attrs) => {
                let Type::Path(ty) = &*item.self_ty else {
                    return;
                };
                // Reading a stored value back makes no new one.
                let trait_name = item.trait_.as_ref().map(|(_, path, _)| last_segment(path));
                if matches!(
                    trait_name.as_deref(),
                    Some("Decode" | "FromRow" | "FromSql")
                ) {
                    return;
                }
                let made_from = item.trait_.as_ref().map(|(_, path, _)| conversion(path));
                let ty = last_segment(&ty.path);
                item.items.into_iter().for_each(|item| match item {
                    ImplItem::Fn(item) if !is_test(&item.attrs) => {
                        let function = Function {
                            is_public: made_from.is_some()
                                || !matches!(item.vis, Visibility::Inherited),
                            signature: item.sig,
                            block: item.block,
                            path: Arc::clone(path),
                        };
                        let own = function.signature.ident.to_string();
                        let name = match &made_from {
                            Some(Some(name)) => (*name).to_owned(),
                            // Not a function that is called by this name alone.
                            Some(None) => format!("{}::{own}", trait_name.as_deref().unwrap_or("")),
                            None => own,
                        };
                        self.add_function(ty.clone(), name, function);
                    }
                    ImplItem::Const(item) => {
                        self.add_constant(path, ty.clone(), &item.ident, item.expr);
                    }
                    _ => {}
                });
            }
            Item::Macro(item) => match item.ident {
                Some(name) => {
                    if let Some(definition) = macro_definition(item.mac.tokens) {
                        self.macros.insert(name.to_string(), definition);
                    }
                }
                None => self
                    .calls
                    .push((Arc::clone(path), item.mac.path, item.mac.tokens)),
            },
            _ => {}
        });
    }

    /// The fields with `#[validate(...)]`, if the struct is a row. Others can be the body of a
    /// request.
    fn read_validated(&mut self, path: &FilePath, item: &ItemStruct) {
        let derives = metas(&item.attrs).into_iter();
        let mut derives = derives
            .filter(|meta| meta.path().is_ident("derive"))
            .flat_map(|meta| flat(meta.to_token_stream()));
        let is_row = derives.any(|one| READ.contains(&&*one) || NAMED.contains(&&*one));
        if !is_row || is_test(&item.attrs) {
            return;
        }
        for field in &item.fields {
            let rules = found(&field.attrs, ("validate", "")).into_iter();
            let rules: Vec<_> = rules.flat_map(|one| options(&one)).collect();
            let has_rule = rules
                .iter()
                .any(|one| !one.path().is_ident("required") && !one.path().is_ident("nested"));
            if let Some(ident) = field.ident.as_ref().filter(|_| has_rule) {
                let definition = Definition::Checked(Box::new(field.ty.clone()), rules);
                self.types.push(RustType::new(
                    format!("{}.{ident}", item.ident),
                    place(path, ident.span()),
                    definition,
                ));
            }
        }
    }

    fn read_type(&mut self, path: &FilePath, name: &syn::Ident, definition: Definition) {
        self.types.push(RustType {
            name: name.to_string(),
            place: place(path, name.span()),
            definition,
            path: Arc::clone(path),
            is_only_for_field: false,
            is_alone: false,
        });
    }

    fn add_function(&mut self, ty: String, name: String, function: Function) {
        self.functions.entry((ty, name)).or_default().push(function);
    }

    fn add_constant(&mut self, path: &FilePath, ty: String, name: &syn::Ident, value: Expr) {
        let key = (ty, name.to_string());
        let found = self.constants.entry(key).or_default();
        found.push((Arc::clone(path), value));
    }

    pub(super) fn function(&self, key: &(String, String), path: &FilePath) -> Option<&Function> {
        let found = self.functions.get(key)?;
        one(found, path, |function| (&function.path, &function.block))
    }
}

/// The name for the function of a trait that makes a type from a text.
fn conversion(path: &SynPath) -> Option<&'static str> {
    let last = path.segments.last()?;
    let from = last
        .arguments
        .to_token_stream()
        .to_string()
        .replace(' ', "");
    match last.ident.to_string().as_str() {
        "FromStr" => Some("from_str"),
        "TryFrom" if from.ends_with("str>") => Some("try_from"),
        "TryFrom" if from.ends_with("String>") => Some("try_from_string"),
        _ => None,
    }
}

/// The parameters and the body of a macro with one arm and no repetition.
fn macro_definition(tokens: TokenStream) -> Option<(Vec<String>, TokenStream)> {
    let mut groups = tokens.into_iter().filter_map(|token| match token {
        TokenTree::Group(group) => Some(group.stream()),
        _ => None,
    });
    let (Some(pattern), Some(body), None) = (groups.next(), groups.next(), groups.next()) else {
        return None;
    };
    let parameters = split_commas(pattern).into_iter().map(|parameter| {
        let mut tokens = parameter.into_iter();
        match (tokens.next(), tokens.next()) {
            (Some(TokenTree::Punct(dollar)), Some(TokenTree::Ident(name)))
                if dollar.as_char() == '$' =>
            {
                Some(name.to_string())
            }
            _ => None,
        }
    });
    Some((parameters.collect::<Option<_>>()?, body))
}

pub(super) fn split_commas(tokens: TokenStream) -> Vec<TokenStream> {
    let is_comma = |token: &TokenTree| matches!(token, TokenTree::Punct(p) if p.as_char() == ',');
    let tokens: Vec<_> = tokens.into_iter().collect();
    tokens
        .split(is_comma)
        .filter(|part| !part.is_empty())
        .map(|part| part.iter().cloned().collect())
        .collect()
}

fn substitute(
    tokens: TokenStream,
    values: &BTreeMap<String, TokenStream>,
    span: Span,
) -> TokenStream {
    let mut tokens = tokens.into_iter().peekable();
    std::iter::from_fn(move || {
        let token = tokens.next()?;
        Some(match token {
            TokenTree::Punct(dollar) if dollar.as_char() == '$' => {
                let value = match tokens.peek() {
                    Some(TokenTree::Ident(name)) => values.get(&name.to_string()).cloned(),
                    _ => None,
                };
                match value {
                    Some(value) => {
                        tokens.next();
                        value
                    }
                    None => TokenTree::Punct(dollar).into(),
                }
            }
            TokenTree::Group(group) => {
                let inner = substitute(group.stream(), values, span);
                let mut new = Group::new(group.delimiter(), inner);
                new.set_span(span);
                debug_assert_ne!(new.delimiter(), Delimiter::None);
                TokenTree::Group(new).into()
            }
            mut other => {
                other.set_span(span);
                other.into()
            }
        })
    })
    .collect()
}
