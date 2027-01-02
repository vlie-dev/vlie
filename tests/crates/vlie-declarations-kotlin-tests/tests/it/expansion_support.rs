// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the typealias expansion tests share: a workspace to expand aliases in,
//! and the written form of an expanded type.

use std::sync::Arc;

use vlie_declarations_kotlin::{
    ExpandedAlias, ExpandedAliasType, ExpandedTypeArg, TypeAliasLoc, expand_type_alias,
    expanded_alias_decl, type_alias_named,
};
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{Item, Name, TypeRef, WildcardBound};
use vlie_salsa::{Db, FileId, SourceFile, TestDb};
use vlie_type_model::Nullability;

use crate::expansion_metadata::Library;

/// A workspace of Kotlin files, read from the last one.
pub struct Aliases {
    pub db: TestDb,
    sources: Vec<SourceFile>,
    /// The directory of the library on the classpath, while it is read.
    _library: Option<tempfile::TempDir>,
}

impl Aliases {
    pub fn new(files: &[&str]) -> Self {
        Self::in_db(TestDb::new(), files)
    }

    /// `files` in `db`, which a test made to watch its queries.
    pub fn in_db(mut db: TestDb, files: &[&str]) -> Self {
        let sources = files.iter().map(|text| db.add_kotlin(text).0).collect();
        db.seal_workspace();
        Self {
            db,
            sources,
            _library: None,
        }
    }

    /// `files` compiled against `library`.
    pub fn with_library(library: &Library, files: &[&str]) -> Self {
        let dir = tempfile::tempdir().expect("a directory");
        let mut db = TestDb::new();
        library.install(dir.path(), &mut db);
        Self {
            _library: Some(dir),
            ..Self::in_db(db, files)
        }
    }

    pub fn db(&self) -> &dyn Db {
        self.db.db()
    }

    /// The file that names are read from.
    pub fn file(&self) -> FileId {
        self.source().file_id(self.db())
    }

    fn source(&self) -> SourceFile {
        *self.sources.last().expect("a file")
    }

    /// Replaces the text of the file at `index`.
    pub fn edit(&mut self, index: usize, text: &str) {
        self.db.set_file_text(self.sources[index], text);
    }

    /// The alias that the dotted `path` names.
    pub fn alias(&self, path: &str) -> TypeAliasLoc<'_> {
        let (qualifier, name) = path.rsplit_once('.').unwrap_or(("", path));
        let qualifier: Vec<Name> = qualifier
            .split('.')
            .filter(|segment| !segment.is_empty())
            .map(Name::new)
            .collect();
        let written = TypeRef::named(qualifier, Name::new(name));
        type_alias_named(self.db(), self.file(), &written)
            .unwrap_or_else(|| panic!("{path} names no alias"))
    }

    pub fn declaration(&self, path: &str) -> ExpandedAlias<'_> {
        expanded_alias_decl(self.db(), self.file(), self.alias(path))
            .unwrap_or_else(|| panic!("{path} has no declaration"))
    }

    /// The type that the alias `path` stands for.
    pub fn body(&self, path: &str) -> Arc<ExpandedAliasType<'_>> {
        self.declaration(path).body
    }

    /// The written form of the type that the alias `path` stands for.
    pub fn text(&self, path: &str) -> String {
        show(self.db(), &self.body(path))
    }

    /// The result type of the function `name`, as written.
    pub fn result_of(&self, name: &str) -> TypeRef {
        let tree = item_tree(self.db(), self.source());
        tree.items
            .iter()
            .find_map(|item| match item {
                Item::Function(function) if function.name.as_str() == name => {
                    function.return_type.clone()
                }
                _ => None,
            })
            .unwrap_or_else(|| panic!("{name} has no result type"))
    }

    /// The written form of `ty` with the alias that it names expanded.
    pub fn expanded(&self, ty: &TypeRef) -> String {
        let expanded = expand_type_alias(self.db(), self.file(), ty);
        written(&expanded.unwrap_or_else(|| panic!("{} names no alias", written(ty))))
    }
}

/// Checks that each written type of `rows` expands to the type beside it, with
/// every class qualified. Both forms of an expansion are checked: the resolved
/// one, and the tree of names that a declaration keeps.
pub fn assert_expansions(declarations: &str, rows: &[(&str, &str)]) {
    use std::fmt::Write as _;
    let mut source = format!("{declarations}\n");
    for (index, (used, _)) in rows.iter().enumerate() {
        writeln!(source, "typealias Use{index} = {used}").expect("a string");
        writeln!(source, "fun use{index}(): {used} = TODO()").expect("a string");
    }
    let aliases = Aliases::new(&[&source]);
    for (index, (used, expected)) in rows.iter().enumerate() {
        let resolved = aliases.text(&format!("Use{index}"));
        assert_eq!(resolved, *expected, "{used}, resolved");
        let named = aliases.expanded(&aliases.result_of(&format!("use{index}")));
        assert_eq!(named, *expected, "{used}, by name");
    }
}

/// The written form of a resolved type. A class shows its package and the
/// classes around it, and a type parameter only its name.
pub fn show(db: &dyn Db, ty: &ExpandedAliasType<'_>) -> String {
    let all = |types: &[Arc<ExpandedAliasType<'_>>]| -> Vec<String> {
        types.iter().map(|ty| show(db, ty)).collect()
    };
    match ty {
        ExpandedAliasType::Class {
            type_id,
            args,
            outer,
            nullable,
        } => {
            let fqn = type_id.fqn(db);
            let name = match outer {
                Some(outer) => {
                    let simple = fqn.class_path.last().expect("a class name");
                    format!("{}.{simple}", show(db, outer))
                }
                None => std::iter::once(fqn.package.as_str())
                    .filter(|package| !package.is_empty())
                    .chain(fqn.class_path.iter().map(|name| name.as_str()))
                    .collect::<Vec<_>>()
                    .join("."),
            };
            let args = args.iter().map(|arg| match arg {
                ExpandedTypeArg::Invariant(ty) => show(db, ty),
                ExpandedTypeArg::Covariant(ty) => format!("out {}", show(db, ty)),
                ExpandedTypeArg::Contravariant(ty) => format!("in {}", show(db, ty)),
                ExpandedTypeArg::Star => "*".to_owned(),
            });
            format!(
                "{name}{}{}",
                angled(&args.collect::<Vec<_>>()),
                mark(*nullable)
            )
        }
        ExpandedAliasType::AliasParam { name, nullable, .. }
        | ExpandedAliasType::EnclosingTypeParam { name, nullable, .. } => {
            format!("{name}{}", mark(*nullable))
        }
        ExpandedAliasType::Function(function) => function_text(
            function.suspend,
            &all(&function.context),
            function.receiver.as_ref().map(|ty| show(db, ty)),
            &all(&function.params),
            &show(db, &function.ret),
            function.nullable,
        ),
        ExpandedAliasType::Array { element, nullable } => {
            format!("{}[]{}", show(db, element), mark(*nullable))
        }
        ExpandedAliasType::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        ExpandedAliasType::DefinitelyNonNull(inner) => format!("({} & Any)", show(db, inner)),
        ExpandedAliasType::Error(_) => "<error>".to_owned(),
    }
}

/// The written form of a type by name.
pub fn written(ty: &TypeRef) -> String {
    let all = |types: &[TypeRef]| -> Vec<String> { types.iter().map(written).collect() };
    match ty {
        TypeRef::Named {
            qualifier,
            name,
            type_args,
            qualifier_args,
            nullable,
        } => {
            let mut text = String::new();
            for (index, segment) in qualifier.iter().enumerate() {
                let args = qualifier_args.get(index).map_or(&[][..], |args| args);
                text += &format!("{segment}{}.", angled(&all(args)));
            }
            format!("{text}{name}{}{}", angled(&all(type_args)), mark(*nullable))
        }
        TypeRef::Function {
            context,
            receiver,
            params,
            ret,
            suspend,
            nullable,
        } => function_text(
            *suspend,
            &all(context),
            receiver.as_deref().map(written),
            &all(params),
            &written(ret),
            *nullable,
        ),
        TypeRef::Wildcard { bound: None } => "*".to_owned(),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Extends, ty)),
        } => format!("out {}", written(ty)),
        TypeRef::Wildcard {
            bound: Some((WildcardBound::Super, ty)),
        } => format!("in {}", written(ty)),
        TypeRef::DefinitelyNonNull(inner) => format!("({} & Any)", written(inner)),
        TypeRef::Array { element, nullable } => {
            format!("{}[]{}", written(element), mark(*nullable))
        }
        TypeRef::Annotated { inner, .. } => format!("@{}", written(inner)),
        TypeRef::Primitive(primitive) => format!("{primitive:?}").to_lowercase(),
        TypeRef::Intersection(parts) => all(parts).join(" & "),
        TypeRef::TypeVariable { name, nullable } => format!("{name}{}", mark(*nullable)),
        TypeRef::Error => "<error>".to_owned(),
    }
}

fn function_text(
    suspend: bool,
    context: &[String],
    receiver: Option<String>,
    params: &[String],
    ret: &str,
    nullable: Nullability,
) -> String {
    let suspend = if suspend { "suspend " } else { "" };
    let context = if context.is_empty() {
        String::new()
    } else {
        format!("context({}) ", context.join(", "))
    };
    let receiver = receiver.map_or_else(String::new, |ty| format!("{ty}."));
    let text = format!(
        "{suspend}{context}{receiver}({}) -> {ret}",
        params.join(", ")
    );
    match nullable {
        Nullability::NotNull => text,
        _ => format!("({text}){}", mark(nullable)),
    }
}

fn angled(args: &[String]) -> String {
    if args.is_empty() {
        String::new()
    } else {
        format!("<{}>", args.join(", "))
    }
}

fn mark(nullable: Nullability) -> &'static str {
    match nullable {
        Nullability::NotNull => "",
        Nullability::Nullable => "?",
        Nullability::Unknown => "!",
    }
}
