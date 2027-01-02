// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Resolution of documentation declaration links in source files (SPC-0282).
//! A Java reference names what javac names with it ([`java`]); a KDoc link
//! is read by its own rules.

pub mod java;
mod parameters;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_item_tree::{Name, TypeRef};
use vlie_parse_queries::SyntaxToken;
use vlie_parse_queries::doc_comment::comment_starting_at;
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use vlie_analysis_symbols::navigation;

use parameters::{Member, Reading, WrittenTypes};

/// A resolved documentation target, in its declaration view.
pub enum DocTarget<'db> {
    /// A declaration with a semantic symbol.
    Symbol(DefKind<'db>),
    /// A declaration with no symbol of its own here: a value parameter of
    /// the documented declaration, or a member of a class a body declares.
    Local(navigation::NavTarget),
}

/// Ranges of declaration links in the documentation comment that starts at
/// `token`: of a Java comment, the references javac reads in it.
pub fn references(token: &SyntaxToken, language: Language) -> Vec<TextRange> {
    if language == Language::Java {
        return java_references(token);
    }
    if token.kind() != SyntaxKind::DOC_COMMENT {
        return Vec::new();
    }
    let text = token.text();
    // Each closing bracket can complete only the most recent opener.
    // Even a long run of unmatched openers scans the comment once.
    let mut start = None;
    let mut ranges = Vec::new();
    for (at, bracket) in text.match_indices(['[', ']']) {
        if bracket == "[" {
            start = Some(at + 1);
        } else if let Some(from) = start.take()
            && !text[at + 1..].starts_with(['[', '('])
            && kdoc_parts(&text[from..at]).is_some()
            && let Ok(offset) = TextSize::try_from(from)
        {
            ranges.push(TextRange::at(
                token.text_range().start() + offset,
                TextSize::of(&text[from..at]),
            ));
        }
    }
    ranges
}

/// Separate the optional signature before splitting any qualified names.
/// A quoted segment is one identifier, including any spaces in its name.
fn kdoc_parts(reference: &str) -> Option<(&str, Option<&str>)> {
    let (path, args) = match reference.split_once('(') {
        Some((path, args)) => (path, Some(args.strip_suffix(')')?)),
        None => (reference, None),
    };
    if args.is_some_and(|args| args.contains(['(', ')', '\n', '\r']))
        || path
            .split_once('#')
            .is_some_and(|(_, member)| member.contains(['#', '.']))
    {
        return None;
    }
    for segment in path.strip_prefix('#').unwrap_or(path).split(['.', '#']) {
        let name = vlie_parse_queries::identifier_name(segment);
        if name.is_empty()
            || name.contains(['`', '\n', '\r'])
            || (name == segment
                && !name
                    .chars()
                    .all(|c| c.is_alphanumeric() || matches!(c, '$' | '_')))
        {
            return None;
        }
    }
    Some((path, args))
}

fn java_references(token: &SyntaxToken) -> Vec<TextRange> {
    let Some(comment) = comment_starting_at(token).and_then(|c| c.parse()) else {
        return Vec::new();
    };
    let start = token.text_range().start();
    let mut ranges: Vec<TextRange> = comment
        .items()
        .iter()
        .filter_map(|item| java::reference_of(item, start))
        .map(|(_, range)| range)
        .collect();
    ranges.sort_by_key(|range| range.start());
    ranges
}

/// Where the documentation reference `reference` of the doc comment `doc`
/// in `file` leads, read in the scope of the declaration `doc` documents.
///
/// A KDoc link that writes parameter types, as `[f(String)]` does, names the
/// overload that takes them: one with those very types, else one with their
/// erasures, `Int?` standing for `Int` too. A type variable and a type that
/// doesn't resolve compare by name. A `vararg` takes its element's type as
/// well as its array, and an extension's receiver isn't written. A link
/// without a list names the first declaration of the name.
pub fn resolve_reference<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    doc: &SyntaxToken,
    reference: &str,
) -> Option<DocTarget<'db>> {
    if file.language(db) == Language::Java {
        // The reference of the comment written as `reference` is.
        let written = |text: &str| -> String { text.split_whitespace().collect() };
        let content = file.content(db);
        let reference = written(reference);
        let range = java_references(doc)
            .into_iter()
            .find(|range| written(&content[*range]) == reference)?;
        return java_reference_at(db, file, range);
    }
    let (reference, args) = kdoc_parts(reference)?;
    let unquoted;
    let reference = if reference.contains('`') {
        unquoted = reference.replace('`', "");
        unquoted.as_str()
    } else {
        reference
    };
    let token = doc.clone();
    let imports = vlie_name_resolution::file_import_map(db, file);
    let context = std::iter::successors(token.next_token(), SyntaxToken::next_token)
        .find(|t| !t.kind().is_trivia())
        .unwrap_or(token);
    let enclosing = navigation::enclosing_class_path(&context);
    let resolve = |path: &str| {
        let mut parts = path.split('.');
        let name = Name::new(parts.next_back()?);
        let ty = TypeRef::Named {
            name,
            qualifier: parts.map(Name::new).collect(),
            type_args: Box::new([]),
            qualifier_args: Box::new([]),
            nullable: vlie_type_model::Nullability::NotNull,
        };
        vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(db, &imports, &ty, &enclosing)
    };
    let view = navigation::view_of(db, file);
    let scope = DocScope {
        db,
        file,
        view,
        context: &context,
        imports: &imports,
        resolve: &resolve,
    };
    let args = match args {
        Some(written) => Some(scope.written_types(written)?),
        None => None,
    };
    let args = args.as_ref();
    if let Some((path, member)) = reference.split_once('#') {
        return scope.member(path, member, args);
    }
    if args.is_none()
        && !reference.contains('.')
        && let Some(target) = parameter(db, file, &context, reference)
    {
        return Some(DocTarget::Local(target));
    }
    if args.is_none()
        && let Some(id) = resolve(reference)
    {
        return Some(DocTarget::Symbol(DefKind::Type(id)));
    }
    let (path, member) = reference.rsplit_once('.').unwrap_or(("", reference));
    scope.member(path, member, args)
}

/// Where the Java documentation reference that spans `range` leads, or
/// `None` where no reference of `file` spans it, or it names no declaration.
pub fn java_reference_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    range: TextRange,
) -> Option<DocTarget<'db>> {
    let targets = java::doc_reference_targets(db, file);
    java_target(db, file, targets.at(range)?)
}

/// The declaration a Java reference's `target` is, one with a place to go.
pub fn java_target<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    target: &java::JavaDocTarget<'db>,
) -> Option<DocTarget<'db>> {
    use java::JavaDocTarget;
    match target {
        JavaDocTarget::Type(id) => Some(DocTarget::Symbol(DefKind::Type(*id))),
        // No symbol names every member of a class that a body declares.
        JavaDocTarget::Member { owner, index, .. }
            if vlie_hir_queries::is_local_or_anonymous(db, *owner) =>
        {
            java::declaration_target(db, file, *owner, *index).map(DocTarget::Local)
        }
        JavaDocTarget::Member { owner, index, .. } => {
            let view = navigation::view_of(db, file);
            let member =
                vlie_declaration_index::type_decl_in(db, view, *owner).member(db, *index)?;
            let symbol = vlie_analysis_symbols::symbol::member_symbol(*owner, &member);
            Some(DocTarget::Symbol(
                vlie_analysis_symbols::symbol::declared_symbol(db, view, &symbol),
            ))
        }
        _ => None,
    }
}

/// The parameter of the declaration around `context` that `name` names.
fn parameter(
    db: &dyn Db,
    file: SourceFile,
    context: &SyntaxToken,
    name: &str,
) -> Option<navigation::NavTarget> {
    let declaration = context.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::KT_FUN_DECL
                | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
                | SyntaxKind::KT_CLASS_DECL
        )
    })?;
    let parameter = declaration
        .descendants()
        .filter(|n| matches!(n.kind(), SyntaxKind::KT_PARAM | SyntaxKind::KT_CLASS_PARAM))
        .find(|n| {
            navigation::header_name(n)
                .is_some_and(|t| vlie_parse_queries::identifier_name(t.text()) == name)
                && !n.ancestors().take_while(|a| a != &declaration).any(|a| {
                    matches!(
                        a.kind(),
                        SyntaxKind::KT_BLOCK
                            | SyntaxKind::KT_CLASS_BODY
                            | SyntaxKind::KT_FUNCTION_TYPE
                            | SyntaxKind::KT_LAMBDA_EXPR
                    )
                })
        })?;
    Some(navigation::NavTarget {
        file: file.file_id(db),
        full_range: navigation::declaration_range(&parameter),
        focus_range: navigation::header_name(&parameter)?.text_range(),
    })
}

/// Where a documentation reference is read: the file, the declaration the
/// comment documents and how its type names resolve.
struct DocScope<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    view: vlie_declaration_index::ClassViewKey<'db>,
    context: &'a SyntaxToken,
    imports: &'a vlie_name_resolution::FileImportMap<'db>,
    resolve: &'a dyn Fn(&str) -> Option<TypeId<'db>>,
}

impl<'db> DocScope<'_, 'db> {
    fn reading(&self) -> Reading<'_, 'db> {
        Reading {
            db: self.db,
            view: self.view,
            imports: self.imports,
        }
    }

    /// The types around the comment, the innermost first, the one it
    /// documents among them.
    fn types_around(&self) -> impl Iterator<Item = TypeId<'db>> {
        self.context
            .parent_ancestors()
            .filter(|n| navigation::is_type_declaration(n.kind()))
            .filter_map(|n| navigation::source_type(self.db, self.file, &n))
    }

    fn written_types(&self, args: &str) -> Option<WrittenTypes<'db>> {
        WrittenTypes::read(self.reading(), self.types_around().next(), args)
    }

    /// The one of `members` that takes `args`, or the first when the link
    /// writes none, as its declaration's symbol.
    fn taking(
        &self,
        mut members: impl Iterator<Item = Member<'db>>,
        args: Option<&WrittenTypes<'db>>,
    ) -> Option<DefKind<'db>> {
        let member = match args {
            Some(args) => args.best_of(self.reading(), members)?,
            None => members.next()?,
        };
        let declared = navigation::type_decl(self.db, self.view, member.owner)
            .member(self.db, member.index)?;
        let symbol = vlie_analysis_symbols::symbol::member_symbol(member.owner, &declared);
        Some(vlie_analysis_symbols::symbol::declared_symbol(
            self.db, self.view, &symbol,
        ))
    }

    /// The member `member` of the type `path` names, or, with no path, of
    /// the types around the comment, their supertypes, then the Kotlin
    /// top-level functions and properties the file sees.
    fn member(
        &self,
        path: &str,
        name: &str,
        args: Option<&WrittenTypes<'db>>,
    ) -> Option<DocTarget<'db>> {
        let find = |owner| self.member_of(owner, name, args);
        let symbol = if path.is_empty() {
            self.types_around().find_map(find)
        } else {
            (self.resolve)(path).and_then(find)
        };
        symbol
            .or_else(|| self.top_level(path, name, args))
            .map(DocTarget::Symbol)
    }

    /// `name` among the members of `owner` and of its supertypes, or its
    /// constructor when `name` is the type's own name.
    fn member_of(
        &self,
        class: TypeId<'db>,
        name: &str,
        args: Option<&WrittenTypes<'db>>,
    ) -> Option<DefKind<'db>> {
        let own_name = class
            .fqn(self.db)
            .class_path
            .last()
            .is_some_and(|simple| simple.as_str() == name);
        let search = |owner: TypeId<'db>, name: &str| {
            let decl = navigation::type_decl(self.db, self.view, owner);
            let named = decl.members_by_name(self.db, &Name::new(name));
            let members = named.iter().map(|found| Member {
                class,
                owner,
                index: found.member_index,
            });
            self.taking(members, args)
        };
        if own_name {
            return search(class, vlie_item_tree::CONSTRUCTOR_NAME);
        }
        search(class, name).or_else(|| {
            vlie_analysis_symbols::reference_types::all_supertypes(self.db, self.view, class)
                .into_iter()
                .find_map(|owner| search(owner, name))
        })
    }

    /// A Kotlin top-level function or property named `name`: in the package
    /// `path` when given, and else what an import names, then the file's own
    /// package, then the packages it imports whole and those Kotlin imports
    /// into each file, the order of Kotlin's scopes. `args` tells overloads
    /// apart as it does for a member.
    fn top_level(
        &self,
        path: &str,
        name: &str,
        args: Option<&WrittenTypes<'db>>,
    ) -> Option<DefKind<'db>> {
        let mut candidates: Vec<(SmolStr, SmolStr)> = Vec::new();
        if path.is_empty() {
            let mut starred: Vec<(SmolStr, SmolStr)> = Vec::new();
            let tree = vlie_item_tree::queries::item_tree(self.db, self.file);
            for import in tree.imports.iter() {
                match import {
                    vlie_item_tree::ImportItem::Named { path, alias } => {
                        let last = alias.as_ref().or(path.last());
                        if last.is_some_and(|l| l.as_str() == name)
                            && let Some((declared, qualifier)) = path.split_last()
                            && !qualifier.is_empty()
                        {
                            candidates.push((join(qualifier), declared.as_str().into()));
                        }
                    }
                    vlie_item_tree::ImportItem::Star { path } => {
                        starred.push((join(path), name.into()));
                    }
                    // A Java import, which no Kotlin file holds.
                    _ => {}
                }
            }
            candidates.push((navigation::file_package(self.db, self.file), name.into()));
            candidates.extend(starred);
            let implied = self.view.target_platform(self.db).kotlin_imports();
            candidates.extend(implied.iter().map(|&package| (package.into(), name.into())));
        } else {
            candidates.push((path.into(), name.into()));
        }
        let from = self.file.file_id(self.db);
        candidates.iter().find_map(|(package, declared)| {
            let source =
                vlie_declaration_index::source_package_members(self.db, from, package, declared)
                    .into_iter()
                    .map(|top| (top.facade, top.item_index));
            let library = vlie_declaration_index::classpath_package_members(
                self.db, self.view, package, declared,
            );
            let members = source.chain(library).map(|(facade, index)| Member {
                class: facade,
                owner: facade,
                index,
            });
            self.taking(members, args)
        })
    }
}

fn join(names: &[Name]) -> SmolStr {
    names
        .iter()
        .map(|n| n.as_str())
        .collect::<Vec<_>>()
        .join(".")
        .into()
}
