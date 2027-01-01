// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Type names, imports, and annotation references in source files.

use crate::scope_helpers::{header_class_id, is_header_type_parameter};
use rustc_hash::FxHashSet;
use vlie_declarations_kotlin::ClassifierLookup;
use vlie_item_tree::TypeRef;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::callables::{CallableLookup, CallableTarget};

use super::{header_name, same_name, type_decl, type_parameters, view_of};

/// The declaration a name in an annotation names that isn't an expression
/// (ADR-0762): a segment of the annotation's own name names a package or a
/// type, as in an `extends` clause, and in Java an element's name, `using` in
/// `@JsonSerialize(using = …)`, names the annotation type's method. The
/// element values are a body's expressions (ADR-0766).
pub fn in_annotation<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let enclosing = enclosing_class_path(token);
    if let Some(symbol) = crate::argument_labels::annotation_label(db, file, token) {
        return Some(symbol);
    }
    let parent = token.parent()?;
    if matches!(
        parent.kind(),
        SyntaxKind::NAME_REF | SyntaxKind::KT_NAME_REF
    ) && let Some(holder) = parent.parent()
    {
        match holder.kind() {
            SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY => {
                let segments: Vec<SyntaxToken> = annotation_name(&holder)
                    .into_iter()
                    .take_while(|t| t.text_range().start() <= token.text_range().start())
                    .collect();
                return qualified_symbol(db, file, holder.kind(), &segments, &enclosing);
            }
            // The key of `key = value`: a single value has no key.
            SyntaxKind::ANNOTATION_ELEM
                if holder.first_child().as_ref() == Some(&parent)
                    && holder
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::EQ) =>
            {
                let annotation = holder.parent()?;
                let owner = resolve_segments(db, file, &annotation_name(&annotation), &enclosing)?;
                let element = type_decl(db, view_of(db, file), owner)
                    .members_by_name(
                        db,
                        &vlie_item_tree::Name::new(vlie_parse_queries::identifier_name(token.text())),
                    )
                    .iter()
                    .find(|m| matches!(m.kind, vlie_declaration_types::MemberDeclKind::Method { .. }))?
                    .member_index;
                return Some(DefKind::Function(vlie_hir_queries::MemberId {
                    owner,
                    index: element,
                }));
            }
            _ => {}
        }
    }
    None
}

/// The segments of the own name of a Java `ANNOTATION` or a Kotlin
/// `KT_ANNOTATION_ENTRY`, without its arguments.
pub fn annotation_name(annotation: &SyntaxNode) -> Vec<SyntaxToken> {
    annotation
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::KT_NAME_REF))
        .filter_map(|c| name_of(&c))
        .collect()
}

/// The identifier of a name reference. In a Kotlin `@[A B]` group the node
/// starts with the space before it.
pub fn name_of(reference: &SyntaxNode) -> Option<SyntaxToken> {
    reference
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// The names of the import whose last name `token` is, that one included.
pub fn import_ending_at(token: &SyntaxToken) -> Option<Vec<SyntaxToken>> {
    let import = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
        )
    })?;
    let segments = name_segments(&import);
    (segments.last() == Some(token)).then_some(segments)
}

/// The member an import's last name names when it isn't a type: a Java
/// `import static p.Util.pad;`, or a Kotlin import of a class's member or of
/// a top-level function or property. Every overload shares the name; the
/// first stands for them, as it does for an import's own semantics.
pub fn imported_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
    projected: bool,
) -> Option<DefKind<'db>> {
    let segments = import_ending_at(token)?;
    let (_, qualifier) = segments.split_last()?;
    let name = vlie_parse_queries::identifier_name(token.text());
    if projected && let Some(member) = members_as_read(db, file, qualifier, name).next() {
        return Some(member);
    }
    imported_class_members(db, file, qualifier, name)
        .into_iter()
        .next()
        .or_else(|| {
            imported_top_level(db, file, qualifier, name)
                .into_iter()
                .next()
                .map(|target| callable_symbol(db, file, target))
        })
}

/// The members and top-level callables that the import of `segments` names,
/// every overload, each as it is declared. A class or typealias the same
/// import names isn't listed: [`qualified_symbol`] gives it.
pub fn imported_callables<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segments: &[SyntaxToken],
) -> Vec<DefKind<'db>> {
    let Some((last, qualifier)) = segments.split_last() else {
        return Vec::new();
    };
    // A Java import names members only when it is static.
    let types_only = !file.language(db).is_kotlin()
        && !last.parent_ancestors().any(|n| {
            n.children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::STATIC_KW)
                && n.kind() == SyntaxKind::IMPORT_DECL
        });
    if types_only {
        return Vec::new();
    }
    let name = vlie_parse_queries::identifier_name(last.text());
    let mut out = class_imports(db, file, qualifier, name);
    for target in imported_top_level(db, file, qualifier, name) {
        if matches!(target, CallableTarget::TypeAlias(_)) {
            continue;
        }
        out.push(callable_symbol(db, file, target));
    }
    unique_declarations(out)
}

/// Projection can give several overloads the same declared symbol.
/// Keep the first occurrence in lookup order.
fn unique_declarations(mut symbols: Vec<DefKind<'_>>) -> Vec<DefKind<'_>> {
    if symbols.len() > 1 {
        let mut seen = FxHashSet::default();
        symbols.retain(|symbol| seen.insert(*symbol));
    }
    symbols
}

/// The members that an import of `name` from the class that `qualifier` spells
/// binds in `file`, one for each declaration. An instance member is none of
/// them unless a Kotlin object holds it.
pub fn imported_class_members<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> Vec<DefKind<'db>> {
    unique_declarations(class_imports(db, file, qualifier, name))
}

/// The declarations of the members that the import binds, some of them
/// several times.
fn class_imports<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> Vec<DefKind<'db>> {
    let view = view_of(db, file);
    members_as_read(db, file, qualifier, name)
        .map(|member| crate::symbol::declared_symbol(db, view, &member))
        .collect()
}

/// The members that the resolver binds the import to, own and inherited
/// ones alike, as the analysis of `file` reads them: a Java static import
/// names a Kotlin class's JVM members.
fn members_as_read<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> impl Iterator<Item = DefKind<'db>> {
    let view = view_of(db, file);
    resolve_segments(db, file, qualifier, &[])
        .into_iter()
        .flat_map(move |owner| vlie_name_resolution::members_imported_from(db, file, owner, name))
        .filter_map(move |member| {
            let found = type_decl(db, view, member.owner).member(db, member.index)?;
            Some(crate::symbol::member_symbol(member.owner, &found))
        })
}

/// The symbol of a top-level Kotlin declaration.
pub fn callable_symbol<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    target: CallableTarget<'db>,
) -> DefKind<'db> {
    let symbol = match target {
        CallableTarget::Function(id) => DefKind::Function(id),
        CallableTarget::Property(id) => DefKind::Property(id),
        CallableTarget::TypeAlias(alias) => alias_symbol(db, alias),
    };
    crate::symbol::declared_symbol(db, view_of(db, file), &symbol)
}

/// The alias declared in the class an import's qualifier names, if visible.
pub fn imported_nested_alias<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> Option<DefKind<'db>> {
    if !file.language(db).is_kotlin() {
        return None;
    }
    let owner = resolve_segments(db, file, qualifier, &[])?;
    let view = view_of(db, file);
    if type_decl(db, view, owner).is_kotlin_file_facade(db) {
        return None;
    }
    let alias = vlie_declarations_kotlin::declared_type_alias(db, view, owner, name)?;
    Some(DefKind::TypeAlias(alias))
}

/// The editor identity of an alias in its declaring compilation.
pub fn alias_symbol<'db>(db: &'db dyn Db, loc: vlie_declaration_index::TypeAliasLoc<'db>) -> DefKind<'db> {
    DefKind::TypeAlias(match loc {
        vlie_declaration_index::TypeAliasLoc::Source { file, item_index } => vlie_declaration_index::TypeAliasLoc::Source {
            file: vlie_salsa::declaring_file(db, file),
            item_index,
        },
        loc => loc,
    })
}

/// The expanded class of an alias in the requesting file's compilation.
pub fn alias_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    loc: vlie_declaration_index::TypeAliasLoc<'db>,
) -> Option<TypeId<'db>> {
    let ty = vlie_declarations_kotlin::aliased_type(db, file.file_id(db), loc)?;
    vlie_name_resolution::resolve_type_ref_to_id(db, &vlie_name_resolution::file_import_map(db, file), &ty)
}

/// The top-level Kotlin declarations `name` of the package that `qualifier`
/// spells.
pub fn imported_top_level<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> Vec<CallableTarget<'db>> {
    let package = package_name(qualifier);
    crate::callables::kotlin_callables(db, file, CallableLookup::Name(name))
        .into_iter()
        .filter(|callable| callable.package == package)
        .map(|callable| callable.target)
        .collect()
}

/// The package index uses identifier names, including for escaped
/// Kotlin segments. Keep token ranges for the original spellings.
fn package_name(segments: &[SyntaxToken]) -> String {
    let mut package = String::new();
    for (index, token) in segments.iter().enumerate() {
        if index != 0 {
            package.push('.');
        }
        package.push_str(vlie_parse_queries::identifier_name(token.text()));
    }
    package
}

/// A package declaration, type reference or import.
pub fn is_qualified_name(kind: SyntaxKind) -> bool {
    is_name_reference(kind)
        || matches!(
            kind,
            SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
        )
}

/// Resolve the same prefix at the cursor and in the reference index.
/// In `a.b.C`, the segment `b` names `a.b`, not every package ending in `b`.
pub fn qualified_symbol<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    kind: SyntaxKind,
    prefix: &[SyntaxToken],
    enclosing: &[smol_str::SmolStr],
) -> Option<DefKind<'db>> {
    let declaration = matches!(
        kind,
        SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
    );
    if kind == SyntaxKind::KT_IMPORT_DIRECTIVE {
        let (name, qualifier) = prefix.split_last()?;
        if import_ending_at(name).is_some() {
            let name = vlie_parse_queries::identifier_name(name.text());
            if let Some(alias) = imported_top_level(db, file, qualifier, name)
                .into_iter()
                .find_map(|target| match target {
                    CallableTarget::TypeAlias(alias) => Some(alias_symbol(db, alias)),
                    _ => None,
                })
                .or_else(|| imported_nested_alias(db, file, qualifier, name))
            {
                return Some(alias);
            }
        }
    }
    if matches!(
        kind,
        SyntaxKind::KT_USER_TYPE | SyntaxKind::KT_ANNOTATION_ENTRY
    ) {
        let (name, qualifier) = prefix.split_last()?;
        let reference = TypeRef::named(
            qualifier
                .iter()
                .map(|t| vlie_item_tree::Name::new(vlie_parse_queries::identifier_name(t.text())))
                .collect::<Vec<_>>(),
            vlie_item_tree::Name::new(vlie_parse_queries::identifier_name(name.text())),
        );
        let from = file.file_id(db);
        let imports = vlie_name_resolution::file_import_map(db, file);
        let header = prefix
            .first()
            .and_then(|token| token.parent())
            .and_then(|node| header_class_id(db, &imports, &node, enclosing));
        let enclosing = if enclosing.is_empty() {
            Vec::new()
        } else {
            let class = vlie_name_resolution::class_on_path(db, &imports, enclosing);
            vlie_declarations_kotlin::class_and_enclosing(db, class)
        };
        let shadowed = qualifier.is_empty()
            && name.parent_ancestors().any(|scope| {
                type_parameters(&scope)
                    .any(|param| header_name(&param).is_some_and(|param| same_name(&param, name)))
            });
        let scope = header.map_or_else(
            || vlie_declaration_index::TypeScope::in_classes(db, from, &enclosing),
            |owner| vlie_declaration_index::TypeScope::for_header(db, from, owner, &enclosing, &[]),
        );
        // A Kotlin type parameter hides no name before a dot.
        if shadowed && is_before_dot(name) {
            let scope = vlie_declaration_index::TypeScope {
                type_parameters: scope.type_parameters.for_qualifier(),
                ..scope
            };
            if let Some(ClassifierLookup::Class { type_id, .. }) =
                vlie_declarations_kotlin::classifier_in_declaration_scope(db, scope, &reference)
            {
                return Some(DefKind::Type(type_id));
            }
        }
        if !shadowed
            && let Some(alias) = vlie_declarations_kotlin::type_alias_in_declaration_scope(db, scope, &reference)
        {
            return Some(alias_symbol(db, alias));
        }
    }
    if !declaration && let Some(tid) = resolve_segments(db, file, prefix, enclosing) {
        return Some(DefKind::Type(tid));
    }
    let package = package_name(prefix);
    if !declaration && !vlie_declaration_index::package_exists(db, file.language(db), &package) {
        return None;
    }
    Some(DefKind::Package(vlie_salsa::Name::new(
        db,
        smol_str::SmolStr::from(package),
    )))
}

/// Whether the next token after `name` is a dot, spaces and comments aside.
fn is_before_dot(name: &SyntaxToken) -> bool {
    std::iter::successors(name.next_token(), SyntaxToken::next_token)
        .find(|token| !token.kind().is_trivia())
        .is_some_and(|token| token.kind() == SyntaxKind::DOT)
}

pub(super) fn in_header<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let (outer, segments) = token
        .parent_ancestors()
        .take_while(|n| !is_type_arguments(n.kind()))
        .filter(|n| is_qualified_name(n.kind()))
        .last()
        .map(|outer| (outer.clone(), name_segments(&outer)))
        .or_else(|| {
            let directive = token
                .parent_ancestors()
                .find(|n| n.kind() == SyntaxKind::MODULE_DIRECTIVE)?;
            let named = directive_type_names(&directive)
                .into_iter()
                .find(|name| name.contains(token))?;
            Some((directive, named))
        })?;
    let end = segments.iter().position(|t| t == token)?;
    qualified_symbol(
        db,
        file,
        outer.kind(),
        &segments[..=end],
        &enclosing_class_path(token),
    )
}

pub fn is_type_arguments(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::TYPE_ARG_LIST | SyntaxKind::KT_TYPE_ARG_LIST
    )
}

/// The identifiers of the qualified name `reference` spells, leaving out
/// the names in its type arguments. One walk over the tree skips each type
/// argument list whole, so a long chain costs time in proportion to its
/// length.
pub fn name_segments(reference: &SyntaxNode) -> Vec<SyntaxToken> {
    if reference.kind() == SyntaxKind::KT_IMPORT_DIRECTIVE {
        return reference
            .children()
            .filter(|node| node.kind() == SyntaxKind::KT_NAME_REF)
            .filter_map(|node| {
                node.last_token()
                    .filter(|token| token.kind() == SyntaxKind::IDENT)
            })
            .collect();
    }
    let mut segments = Vec::new();
    let mut walk = reference.preorder_with_tokens();
    while let Some(event) = walk.next() {
        match event {
            rowan::WalkEvent::Enter(rowan::NodeOrToken::Node(node))
                if node != *reference && is_type_arguments(node.kind()) =>
            {
                walk.skip_subtree();
            }
            rowan::WalkEvent::Enter(rowan::NodeOrToken::Token(token))
                if token.kind() == SyntaxKind::IDENT =>
            {
                segments.push(token);
            }
            _ => {}
        }
    }
    segments
}

/// The keyword of the module directive `directive` and the names it lists,
/// each by its segments: of `exports p to m, n`, the package and then the
/// modules.
pub fn directive_names(
    directive: &SyntaxNode,
) -> (Option<smol_str::SmolStr>, Vec<Vec<SyntaxToken>>) {
    let (keyword, names) = crate::scope_helpers::directive_operand_segments(directive);
    let segment = |range| match directive.covering_element(range) {
        rowan::NodeOrToken::Node(reference) => name_of(&reference),
        rowan::NodeOrToken::Token(token) => Some(token),
    };
    let names = names
        .into_iter()
        .map(|name| {
            name.into_iter()
                .filter_map(|(_, range)| segment(range))
                .collect()
        })
        .collect();
    (keyword, names)
}

/// The names of the types that the module directive `directive` lists: the
/// service of a `uses`, or the service of a `provides` and then its providers
/// (JLS 7.7.3, 7.7.4). Any other directive names modules and packages.
pub fn directive_type_names(directive: &SyntaxNode) -> Vec<Vec<SyntaxToken>> {
    match directive_names(directive) {
        (Some(keyword), names) if matches!(keyword.as_str(), "uses" | "provides") => names,
        _ => Vec::new(),
    }
}

/// Whether nodes of `kind` spell a qualified name that names a type: a
/// type reference or an import.
pub fn is_name_reference(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_TYPE
            | SyntaxKind::KT_USER_TYPE
            | SyntaxKind::IMPORT_DECL
            | SyntaxKind::KT_IMPORT_DIRECTIVE
    )
}

/// The type the qualified name `segments` names, resolved in the scope of
/// the classes `enclosing` names. A type parameter of the class whose header
/// holds the name hides it, in Kotlin only a name of one segment.
pub fn resolve_segments<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segments: &[SyntaxToken],
    enclosing: &[smol_str::SmolStr],
) -> Option<TypeId<'db>> {
    let (name, qualifier) = segments.split_last()?;
    let head = segments.first()?;
    let hides_head = qualifier.is_empty() || !file.language(db).is_kotlin();
    if hides_head
        && head.parent().is_some_and(|node| {
            is_header_type_parameter(&node, vlie_parse_queries::identifier_name(head.text()))
        })
    {
        return None;
    }
    let type_ref = TypeRef::Named {
        qualifier: qualifier
            .iter()
            .map(|t| vlie_item_tree::Name::new(vlie_parse_queries::identifier_name(t.text())))
            .collect(),
        name: vlie_item_tree::Name::new(vlie_parse_queries::identifier_name(name.text())),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        // Nullability plays no part in resolving a name.
        nullable: vlie_type_model::Nullability::NotNull,
    };
    let imports = vlie_name_resolution::file_import_map(db, file);
    if let Some(owner) = head
        .parent()
        .and_then(|node| header_class_id(db, &imports, &node, enclosing))
    {
        return vlie_name_resolution::resolve_supertype_ref(db, owner, &type_ref);
    }
    vlie_name_resolution::resolve_type_ref_to_id_in_class_scope(db, &imports, &type_ref, enclosing)
}

/// The names of the classes around `token`, outermost first, leaving out
/// those whose header holds it.
pub fn enclosing_class_path(token: &SyntaxToken) -> Vec<smol_str::SmolStr> {
    let mut path: Vec<smol_str::SmolStr> = token
        .parent()
        .iter()
        .flat_map(crate::scope_helpers::classes_in_scope)
        .filter_map(|n| super::declarations::type_name(&n))
        .collect();
    path.reverse();
    path
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    fn test_db_with_fixtures(src: &str, kotlin: bool) -> (TestDb, SourceFile) {
        let (mut db, sf) = if kotlin {
            TestDb::single_kotlin(src)
        } else {
            TestDb::single_java(src)
        };
        let fixtures = std::path::PathBuf::from(env!("CARGO_MANIFEST_DIR"))
            .join("../../../tests/crates/vlie-binary-library-tests/tests/fixtures");
        let jars: std::sync::Arc<[vlie_salsa::JarEntry]> = std::sync::Arc::from(vec![
            vlie_salsa::JarEntry::new(fixtures.join("kotlin-fixtures.jar"), [1u8; 16]),
            vlie_salsa::JarEntry::new(fixtures.join("java-fixtures.jar"), [2u8; 16]),
            vlie_salsa::JarEntry::new(fixtures.join("kotlin-legacy-1.3.jar"), [3u8; 16]),
            vlie_salsa::JarEntry::new(fixtures.join("kotlin-java-overloads.jar"), [4u8; 16]),
        ]);
        let cp = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(cp);
        db.seal_workspace();
        (db, sf)
    }

    fn import_qualifier_tokens(db: &dyn Db, sf: SourceFile) -> Vec<SyntaxToken> {
        let root = SyntaxNode::new_root(vlie_parse_queries::queries::full_cst(db, sf).green().clone());
        let import = root
            .descendants()
            .find(|n| {
                matches!(
                    n.kind(),
                    SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE
                )
            })
            .expect("fixture should contain an import directive");
        let segments = name_segments(&import);
        segments[..segments.len() - 1].to_vec()
    }

    /// The members that `import`, of a class, brings into a file that is
    /// Kotlin or else Java.
    fn library_members(import: &str, kotlin: bool) -> Vec<&'static str> {
        let (db, file) = test_db_with_fixtures(import, kotlin);
        let db = db.db();
        let qualifier = import_qualifier_tokens(db, file);
        let name = import
            .trim_end_matches(['\n', ';'])
            .rsplit('.')
            .next()
            .unwrap();
        imported_class_members(db, file, &qualifier, name)
            .iter()
            .map(|member| match member {
                DefKind::Function(_) => "function",
                DefKind::Property(_) => "property",
                DefKind::Field(_) => "field",
                _ => "other",
            })
            .collect()
    }

    /// A Kotlin import of a compiled object's member reads the metadata, so
    /// it finds no getter and no `$default` bridge. A Java static import
    /// reads the JVM's members.
    #[test]
    fn an_import_names_the_members_of_a_compiled_class_that_take_no_instance() {
        for (import, kotlin, members) in [
            (
                "lib13.Greeter.Companion.DEFAULT_NAME",
                true,
                &["property"][..],
            ),
            ("lib13.Greeter.Companion.create", true, &["function"]),
            ("lib13.Greeter.Companion.getDEFAULT_NAME", true, &[]),
            ("lib13.Greeter.Companion.create$default", true, &[]),
            (
                "lib.overloads.VisibleOverloads.pick",
                true,
                &["function"; 2],
            ),
            ("com.example.Consts.I", true, &["field"]),
            ("lib13.Greeter.Companion", false, &["field"]),
            (
                "lib.overloads.VisibleOverloads.pick",
                false,
                &["function"; 2],
            ),
            ("com.example.Consts.I", false, &["field"]),
        ] {
            let text = if kotlin {
                format!("import {import}\n")
            } else {
                format!("import static {import};\n")
            };
            assert_eq!(library_members(&text, kotlin), members, "{text}");
        }
    }

    /// JLS 7.5.3: a static import names no instance member, and a Kotlin
    /// import of a class that is no object does neither.
    #[test]
    fn an_import_names_no_instance_member_of_a_compiled_class() {
        for (import, kotlin) in [
            ("com.example.DataPoint.x", true),
            ("com.example.DataPoint.copy", true),
            ("com.example.Animal.getName", true),
            ("com.example.DataPoint.getX", false),
            ("com.example.Animal.getName", false),
        ] {
            let text = if kotlin {
                format!("import {import}\n")
            } else {
                format!("import static {import};\n")
            };
            assert!(library_members(&text, kotlin).is_empty(), "{text}");
        }
    }

    /// Before a dot, a Kotlin type parameter hides neither the package nor
    /// the class of its name, in a class header, a class body or a function.
    #[test]
    fn a_kotlin_type_parameter_hides_no_name_before_a_dot() {
        let library = "package p\nopen class Base\nopen class Helper { open class Inner }\n";
        let text = "package q\nimport p.Helper\n\
                    class A<p> : p.Base()\n\
                    class B<Helper> : Helper.Inner() { val x: Helper.Inner? = null }\n\
                    class C<p, Helper>(val y: p.Helper) { val z: Helper? = null }\n\
                    fun <p, Helper> f(a: p.Base, b: Helper.Inner) {}\n";
        let mut db = TestDb::new();
        let (declared, _) = db.add_kotlin(library);
        let (file, _) = db.add_kotlin(text);
        db.seal_workspace();
        let db = db.db();
        let class = |name: &str| {
            let at = library.find(&format!("class {name}")).unwrap() + "class ".len();
            super::super::symbol_at(db, declared, u32::try_from(at).unwrap().into())
        };
        let mut checked = 0;
        for (written, expected) in [("p.Base", "Base"), ("Helper.Inner", "Inner")] {
            for (at, _) in text.match_indices(written) {
                let (qualifier, _) = written.split_once('.').unwrap();
                let symbol = |at: usize| {
                    super::super::symbol_at(db, file, u32::try_from(at).unwrap().into())
                };
                assert!(symbol(at + qualifier.len() + 1) == class(expected), "{at}");
                match symbol(at) {
                    Some(DefKind::Package(name)) => assert_eq!(name.text(db), "p"),
                    found => assert!(found.is_some() && found == class(qualifier), "{at}"),
                }
                checked += 1;
            }
        }
        assert_eq!(checked, 5);
        // The whole name `Helper` is the type parameter.
        let whole = text.find("Helper? = null").unwrap();
        let found = super::super::symbol_at(db, file, u32::try_from(whole).unwrap().into());
        assert!(matches!(found, Some(DefKind::TypeParam { index: 1, .. })));
    }

    #[test]
    fn quoted_package_tracks_callable_and_type_edits_in_both_languages() {
        let mut fixture = TestDb::new();
        let (library, _) = fixture.add_kotlin("package p.`in`\nfun run() {}");
        let (kotlin, _) = fixture.add_kotlin("import p.`in`.run\n");
        let (java, _) = fixture.add_java("import p.in.Box;");
        fixture.seal_workspace();
        let package = |db: &dyn Db, file: SourceFile| {
            let prefix = import_qualifier_tokens(db, file);
            let kind = if file.language(db).is_kotlin() {
                SyntaxKind::KT_IMPORT_DIRECTIVE
            } else {
                SyntaxKind::IMPORT_DECL
            };
            match qualified_symbol(db, file, kind, &prefix, &[]) {
                Some(DefKind::Package(name)) => Some(name.text(db)),
                _ => None,
            }
        };
        assert_eq!(package(fixture.db(), kotlin).as_deref(), Some("p.in"));
        // A function emits a JVM file facade. A type alias alone does not.
        assert_eq!(package(fixture.db(), java).as_deref(), Some("p.in"));
        fixture.set_file_text(library, "package p.`in`\ntypealias Box = String");
        assert_eq!(package(fixture.db(), kotlin).as_deref(), Some("p.in"));
        assert_eq!(package(fixture.db(), java), None);
        fixture.set_file_text(library, "package p.`in`\nclass Box");
        assert_eq!(package(fixture.db(), java).as_deref(), Some("p.in"));
        assert_eq!(package(fixture.db(), kotlin), package(fixture.db(), java));
        fixture.set_file_text(library, "package other\nclass Box");
        assert_eq!(package(fixture.db(), kotlin), None);
        assert_eq!(package(fixture.db(), java), None);
    }

    #[test]
    fn enclosing_class_path_strips_backticks_and_names_unnamed_companion() {
        let (db, file) = TestDb::single_kotlin("class `in` { companion object { val x = 1 } }\n");
        let root = vlie_parse_queries::queries::full_cst(db.db(), file).cst();
        let x_tok = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .find(|t| t.text() == "x")
            .expect("x token");
        assert_eq!(enclosing_class_path(&x_tok), ["in", "Companion"]);
    }
}
