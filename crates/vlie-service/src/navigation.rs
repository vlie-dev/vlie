// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Go to definition (SPC-0280): from the name at an offset to the
//! declaration it names.
//!
//! The answer comes from results the analysis already has. Inside a body,
//! inference records a definition for every call, path, field access and
//! method reference, and the body's source map leads from the offset to the
//! expression. In a declaration header or an import, the qualified name at
//! the offset resolves in the enclosing class scope, as JLS §6.5.5.1 orders
//! it, as does an annotation's name and a class literal among its
//! arguments, and an annotation element's name names the annotation type's
//! method. On a declaration's own name, the declaration is its own
//! definition.

mod companion;

pub(crate) use companion::unnamed_companion_at;

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashMap;
use vlie_common::{FileId, SyntaxKind};
use vlie_def::{TypeRef, declaration_nodes};
use vlie_hir::{DefKind, ExprId, FunctionLoc};
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile, TypeId};

use crate::callables::{CallableLookup, CallableTarget};

/// Where a definition is.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct NavTarget {
    /// The file that declares it.
    pub file: FileId,
    /// The whole declaration.
    pub full_range: TextRange,
    /// The declared name, where the editor puts the cursor.
    pub focus_range: TextRange,
}

/// Where a navigation request leads: a declaration in a workspace file, or
/// one in a library class's read-only document (ADR-0448).
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Destination {
    /// A declaration in a workspace file.
    Workspace(NavTarget),
    /// A declaration in a library or JDK class.
    Library(crate::library::LibraryLocation),
}

/// The definitions of the name at `offset` in `file`, empty when the
/// offset is on no name or the name resolves to nothing declared in the
/// workspace or a library.
pub fn definition(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    if db.availability() < vlie_salsa::AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let imported = imported_declarations(db, file, offset);
    if !imported.is_empty() {
        return imported;
    }
    let from = Some(file.file_id(db));
    lookup_symbols(db, file, offset, true)
        .iter()
        .filter_map(|symbol| destination(db, from, symbol))
        .collect()
}

/// Where `kind` is declared: its source declaration, or else its
/// declaration in the document of the library class's copy the compilation
/// of `from`, the requesting file, reads (ADR-0571).
pub fn destination(
    db: &dyn Db,
    from: Option<vlie_salsa::FileId>,
    kind: &DefKind<'_>,
) -> Option<Destination> {
    let view = from.map_or(vlie_def::ClassViewKey::POOL, |file| {
        vlie_def::ClassViewKey::of_file(db, file).declared()
    });
    destination_in(db, view, kind)
}

/// The destination of a symbol in the view that supplied its member index.
pub(crate) fn destination_in<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kind: &DefKind<'db>,
) -> Option<Destination> {
    let found = def_target(db, kind)
        .map(Destination::Workspace)
        .or_else(|| crate::library::library_location_in(db, view, kind).map(Destination::Library));
    // A constructor no declaration writes, a class's implicit one, is
    // declared by its class.
    match (found, kind) {
        (None, DefKind::Constructor(member)) => {
            destination_in(db, view, &DefKind::Type(member.owner))
        }
        (found, _) => found,
    }
}

/// Recover the declaration represented by a workspace navigation result.
/// A local class is found at its name. The focus of an anonymous class names
/// its supertype, so the complete declaration range also participates in
/// identifying it.
pub fn declaration_for_target<'db>(db: &'db dyn Db, nav: &NavTarget) -> Option<DefKind<'db>> {
    let file = db.lookup_file(nav.file)?;
    if let Some(symbol) = symbols_at(db, file, nav.focus_range.start())
        .into_iter()
        .find(|symbol| def_target(db, symbol).as_ref() == Some(nav))
    {
        return Some(symbol);
    }
    let body_classes = [nav.focus_range.start(), nav.full_range.start()]
        .into_iter()
        .filter_map(|offset| crate::hierarchy::body_class_at(db, file, offset));
    unnamed_companion_at(db, file, nav.full_range.start())
        .into_iter()
        .chain(body_classes)
        .map(DefKind::Type)
        .find(|symbol| def_target(db, symbol).as_ref() == Some(nav))
}

/// The symbol the name at `offset` declares or names, or the function the
/// Kotlin operator there calls: the first of [`symbols_at`], for a feature
/// that shows one.
pub fn symbol_at<'db>(db: &'db dyn Db, file: SourceFile, offset: TextSize) -> Option<DefKind<'db>> {
    symbols_at(db, file, offset).into_iter().next()
}

/// The symbols the name at `offset` declares or names, or the function the
/// Kotlin operator there calls, which go to definition, find references,
/// highlights and the call hierarchy all start from (REQ-9929). A name has
/// one symbol, except the target of a Kotlin `++`, `--` or compound
/// assignment to the property of a Java getter, which names the getter and
/// then the setter (REQ-9971).
pub fn symbols_at<'db>(db: &'db dyn Db, file: SourceFile, offset: TextSize) -> Vec<DefKind<'db>> {
    lookup_symbols(db, file, offset, false)
}

/// The symbols the name at `offset` declares or names, as [`symbols_at`]
/// lists them, whatever operator touches the name: what an editor renames
/// there.
pub(crate) fn named_symbols_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Vec<DefKind<'db>> {
    symbols_with(db, file, false, |root| identifier_at(root, offset))
}

/// The constructor that a `this(...)` or `super(...)` delegation keyword at
/// `offset` resolves to, if unambiguous.
pub(crate) fn delegation_symbol_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Option<DefKind<'db>> {
    symbols_with(db, file, false, |root| delegation_at(root, offset))
        .into_iter()
        .next()
}

/// [`symbols_at`], or with `overloads` what go to definition leads to: a call
/// that selects no overload names every candidate, and the `this` or `super`
/// of a constructor delegation names its constructor.
fn lookup_symbols<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
    overloads: bool,
) -> Vec<DefKind<'db>> {
    symbols_with(db, file, overloads, |root| {
        use_at(root, offset).or_else(|| {
            if overloads {
                delegation_at(root, offset)
            } else {
                None
            }
        })
    })
}

/// The symbols of the token that `find` selects in the tree of `file`.
fn symbols_with<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    overloads: bool,
    find: impl FnOnce(&SyntaxNode) -> Option<SyntaxToken>,
) -> Vec<DefKind<'db>> {
    let level = db.availability();
    if level < AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let Some(token) = find(&root) else {
        return Vec::new();
    };
    if is_delegate_by(&token) {
        return if level == AvailabilityLevel::FullSemantic {
            delegate_in_body(db, file, &token).into_iter().collect()
        } else {
            Vec::new()
        };
    }
    let lookup = if overloads {
        BodyLookup::Overloads
    } else {
        BodyLookup::Declared
    };
    if crate::spelling::is_operator_use(&token) {
        // An operator names only the functions its expression calls.
        return if level == AvailabilityLevel::FullSemantic {
            in_body(db, file, &token, lookup)
        } else {
            Vec::new()
        };
    }
    // A Kotlin `val` parameter is a constructor parameter too, and the
    // property it declares is the symbol a user means at its name. A local
    // is never a declaration node's name, so the declarations, found from
    // the file's spans, come before the locals, whose search walks every
    // body of the file (BUG-0906).
    let declared = header_parameter_declared_here(db, file, &token)
        .or_else(|| anonymous_member_declared_here(db, file, &token))
        .or_else(|| declared_here(db, file, &token))
        .or_else(|| local_declared_here(db, file, &token))
        .or_else(|| in_annotation(db, file, &token));
    if let Some(symbol) = declared {
        return vec![symbol];
    }
    if file.language(db).is_kotlin()
        && let Some(alias @ DefKind::TypeAlias(_)) = in_header(db, file, &token)
    {
        return vec![alias];
    }
    if level == AvailabilityLevel::FullSemantic {
        let symbols = in_body(db, file, &token, lookup);
        if !symbols.is_empty() {
            return symbols;
        }
    }
    class_type_parameter(db, file, &token)
        .or_else(|| in_header(db, file, &token))
        .or_else(|| imported_member(db, file, &token, false))
        .into_iter()
        .collect()
}

/// The declaration a name in an annotation names that isn't an expression
/// (ADR-0762): a segment of the annotation's own name names a package or a
/// type, as in an `extends` clause, and in Java an element's name, `using` in
/// `@JsonSerialize(using = …)`, names the annotation type's method. The
/// element values are a body's expressions (ADR-0766).
pub(crate) fn in_annotation<'db>(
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
                        &vlie_def::Name::new(vlie_parser::identifier_name(token.text())),
                    )
                    .iter()
                    .find(|m| matches!(m.kind, vlie_def::MemberDeclKind::Method { .. }))?
                    .member_index;
                return Some(DefKind::Function(vlie_hir::MemberId {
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
pub(crate) fn annotation_name(annotation: &SyntaxNode) -> Vec<SyntaxToken> {
    annotation
        .children()
        .filter(|c| matches!(c.kind(), SyntaxKind::NAME_REF | SyntaxKind::KT_NAME_REF))
        .filter_map(|c| name_of(&c))
        .collect()
}

/// The identifier of a name reference. In a Kotlin `@[A B]` group the node
/// starts with the space before it.
pub(crate) fn name_of(reference: &SyntaxNode) -> Option<SyntaxToken> {
    reference
        .children_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

/// The names of the import whose last name `token` is, that one included.
fn import_ending_at(token: &SyntaxToken) -> Option<Vec<SyntaxToken>> {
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
pub(crate) fn imported_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
    projected: bool,
) -> Option<DefKind<'db>> {
    let segments = import_ending_at(token)?;
    let (_, qualifier) = segments.split_last()?;
    let name = vlie_parser::identifier_name(token.text());
    if projected
        && let Some(owner) = resolve_segments(db, file, qualifier, &[])
        && let Some(member) = type_decl(db, view_of(db, file), owner)
            .members_by_name(db, &vlie_def::Name::new(name))
            .first()
    {
        return Some(crate::symbol::member_symbol(owner, member));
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
pub(crate) fn imported_callables<'db>(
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
    let name = vlie_parser::identifier_name(last.text());
    let mut out = imported_class_members(db, file, qualifier, name);
    for target in imported_top_level(db, file, qualifier, name) {
        if matches!(target, CallableTarget::TypeAlias(_)) {
            continue;
        }
        let symbol = callable_symbol(db, file, target);
        if !out.contains(&symbol) {
            out.push(symbol);
        }
    }
    out
}

/// The members named `name` of the class that `qualifier` spells, one for
/// each declaration.
fn imported_class_members<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> Vec<DefKind<'db>> {
    let Some(owner) = resolve_segments(db, file, qualifier, &[]) else {
        return Vec::new();
    };
    // The import reads the members as the file's analysis does, so a Java
    // static import names a Kotlin class's JVM members.
    let view = view_of(db, file);
    let decl = type_decl(db, view, owner);
    let mut out = Vec::new();
    for member in decl.members_by_name(db, &vlie_def::Name::new(name)).iter() {
        let member = crate::symbol::member_symbol(owner, member);
        let declared = crate::symbol::declared_symbol(db, view, &member);
        if !out.contains(&declared) {
            out.push(declared);
        }
    }
    out
}

/// The symbol of a top-level Kotlin declaration.
fn callable_symbol<'db>(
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
fn imported_nested_alias<'db>(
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
    let alias = vlie_def::declared_type_alias(db, view, owner, name)?;
    Some(DefKind::TypeAlias(alias))
}

/// The editor identity of an alias in its declaring compilation.
pub(crate) fn alias_symbol<'db>(db: &'db dyn Db, loc: vlie_def::TypeAliasLoc<'db>) -> DefKind<'db> {
    DefKind::TypeAlias(match loc {
        vlie_def::TypeAliasLoc::Source { file, item_index } => vlie_def::TypeAliasLoc::Source {
            file: vlie_salsa::declaring_file(db, file),
            item_index,
        },
        loc => loc,
    })
}

/// The expanded class of an alias in the requesting file's compilation.
pub(crate) fn alias_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    loc: vlie_def::TypeAliasLoc<'db>,
) -> Option<TypeId<'db>> {
    let ty = vlie_def::aliased_type(db, file.file_id(db), loc)?;
    vlie_resolve::resolve_type_ref_to_id(db, &vlie_resolve::file_import_map(db, file), &ty)
}

/// Every declaration the import whose last name is at `offset` imports: the
/// class of the name, the members of a class, and in Kotlin the typealias
/// and each top-level function and property. Empty anywhere else.
fn imported_declarations(db: &dyn Db, file: SourceFile, offset: TextSize) -> Vec<Destination> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let Some(token) = identifier_at(&root, offset) else {
        return Vec::new();
    };
    let Some(segments) = import_ending_at(&token) else {
        return Vec::new();
    };
    let [qualifier @ .., _] = &segments[..] else {
        return Vec::new();
    };
    let name = vlie_parser::identifier_name(token.text());
    let from = file.file_id(db);
    let top_level = imported_top_level(db, file, qualifier, name);
    let alias = imported_nested_alias(db, file, qualifier, name);
    // The import denotes the alias declaration, even when its type expands to a class.
    let aliased = alias.is_some()
        || top_level
            .iter()
            .any(|t| matches!(t, CallableTarget::TypeAlias(_)));
    let class = resolve_segments(db, file, &segments, &[]).filter(|_| !aliased);
    let members = imported_class_members(db, file, qualifier, name);
    let mut out: Vec<Destination> = Vec::new();
    let mut add = |found: Option<Destination>| {
        out.extend(found.filter(|found| !out.contains(found)));
    };
    for symbol in class.map(DefKind::Type).into_iter().chain(members) {
        add(destination(db, Some(from), &symbol));
    }
    for target in top_level {
        add(destination(
            db,
            Some(from),
            &callable_symbol(db, file, target),
        ));
    }
    if let Some(alias) = alias {
        add(destination(db, Some(from), &alias));
    }
    out
}

/// The top-level Kotlin declarations `name` of the package that `qualifier`
/// spells.
fn imported_top_level<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    qualifier: &[SyntaxToken],
    name: &str,
) -> Vec<CallableTarget<'db>> {
    let package: Vec<&str> = qualifier
        .iter()
        .map(|segment| vlie_parser::identifier_name(segment.text()))
        .collect();
    let package = package.join(".");
    crate::callables::kotlin_callables(db, file, CallableLookup::Name(name))
        .into_iter()
        .filter(|callable| callable.package == package)
        .map(|callable| callable.target)
        .collect()
}

/// The type parameters a class or method declaration declares, in order.
pub(crate) fn type_parameters(declaration: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    declaration
        .children()
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_PARAM_LIST | SyntaxKind::KT_TYPE_PARAM_LIST
            )
        })
        .flat_map(|list| list.children())
        .filter(|c| matches!(c.kind(), SyntaxKind::TYPE_PARAM | SyntaxKind::KT_TYPE_PARAM))
}

/// The class type parameter `token` declares or names as a type: the
/// nearest declaration around it that declares a type parameter of its
/// name decides, so a method's own parameter hides a class's. A method's
/// type parameter has no symbol, because `DefKind::TypeParam` names only a
/// class's.
fn class_type_parameter<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let declares = token.parent_ancestors().any(|n| {
        matches!(n.kind(), SyntaxKind::TYPE_PARAM | SyntaxKind::KT_TYPE_PARAM)
            && header_name(&n).is_some_and(|name| name == *token)
    });
    let names_a_type = token
        .parent_ancestors()
        .find(|n| matches!(n.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE))
        .is_some_and(|reference| {
            // Only a simple name, never `Outer.T`, can name a type parameter.
            reference
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .is_some_and(|first| first == *token)
                && !reference
                    .descendants_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::DOT)
        });
    if !declares && !names_a_type {
        return None;
    }
    for scope in token.parent_ancestors() {
        let Some(index) = type_parameters(&scope)
            .position(|p| header_name(&p).is_some_and(|name| same_name(&name, token)))
        else {
            continue;
        };
        if !is_type_declaration(scope.kind()) {
            return None;
        }
        let owner = source_type(db, file, &scope)?;
        return Some(DefKind::TypeParam {
            owner,
            index: u16::try_from(index).ok()?,
        });
    }
    None
}

/// The range of the name or the Kotlin operator at `offset`, which a go-to
/// link starts from (SPC-0280).
pub fn name_at(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<TextRange> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    use_at(&root, offset)
        .filter(|token| !constructor_keyword(token))
        .or_else(|| delegation_at(&root, offset))
        .map(|token| token.text_range())
}

/// The token at `offset` that can use a symbol: an identifier, or a Kotlin
/// operator that can call a function by convention. Where the two touch, as
/// in `a+b`, the one that starts at `offset` comes first, so the start of
/// every range that find references reports selects its own token.
pub(crate) fn use_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    token_that(root, offset, |token| {
        token.kind() == SyntaxKind::IDENT
            || crate::spelling::is_operator_use(token)
            || is_delegate_by(token)
    })
}

/// Whether `token` is the `by` of a delegated property, which calls the
/// delegate's accessor operators.
fn is_delegate_by(token: &SyntaxToken) -> bool {
    token.parent().is_some_and(|node| {
        node.kind() == SyntaxKind::KT_PROPERTY_DELEGATE
            && node
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|child| !child.kind().is_trivia())
                .as_ref()
                == Some(token)
    })
}

/// The function that the `by` at `token` reads the property with, `getValue`,
/// or else the first other one it calls.
fn delegate_in_body<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let view = view_of(db, file);
    file_bodies(db, file).into_iter().find_map(|func| {
        let body = vlie_hir::function_body(db, func);
        let site = body.source_map.convention_sites.iter().find(|site| {
            site.kind == vlie_hir::ConventionSiteKind::Delegate && site.range == token.text_range()
        })?;
        let inference = vlie_infer::inference(db, func);
        let mut called = crate::spelling::convention_resolutions(db, view, &inference, site);
        let get_value = called.iter().position(|symbol| {
            def_name(db, view.declared(), symbol).as_deref() == Some("getValue")
        });
        (!called.is_empty()).then(|| called.swap_remove(get_value.unwrap_or(0)))
    })
}

/// The identifier at `offset`, the one after it when two touch.
pub(crate) fn identifier_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    token_that(root, offset, |token| token.kind() == SyntaxKind::IDENT)
}

/// The token at `offset` that `matches`, the one after it when two do.
fn token_that(
    root: &SyntaxNode,
    offset: TextSize,
    matches: impl Fn(&SyntaxToken) -> bool,
) -> Option<SyntaxToken> {
    let at = vlie_parser::positioning::token_at_offset(root, offset);
    at.clone()
        .right_biased()
        .filter(&matches)
        .or_else(|| at.left_biased().filter(&matches))
}

/// A constructor delegation keyword in callee position.
fn delegation_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let at = vlie_parser::positioning::token_at_offset(root, offset);
    let is_delegation = |token: &SyntaxToken| {
        let Some(parent) = token.parent() else {
            return false;
        };
        match token.kind() {
            SyntaxKind::KT_THIS_KW | SyntaxKind::KT_SUPER_KW => {
                parent.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL
            }
            SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW => {
                matches!(
                    parent.kind(),
                    SyntaxKind::THIS_EXPR | SyntaxKind::SUPER_EXPR
                ) && parent.parent().is_some_and(|call| {
                    call.kind() == SyntaxKind::CALL_EXPR
                        && call.first_child().as_ref() == Some(&parent)
                        && !call
                            .children_with_tokens()
                            .any(|child| child.kind() == SyntaxKind::DOT)
                })
            }
            _ => false,
        }
    };
    at.clone()
        .right_biased()
        .filter(is_delegation)
        .or_else(|| at.left_biased().filter(is_delegation))
}

/// The contextual constructor keyword is a navigation anchor, without
/// spelling an identifier that can be renamed.
pub(crate) fn constructor_keyword(token: &SyntaxToken) -> bool {
    token.text() == "constructor"
        && token.parent().is_some_and(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_PRIMARY_CONSTRUCTOR | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            )
        })
}

/// Whether the identifier `token` spells `name`, in backticks or not.
pub(crate) fn names(token: &SyntaxToken, name: &str) -> bool {
    vlie_parser::identifier_name(token.text()) == name
}

/// Whether two identifiers spell one name.
pub(crate) fn same_name(a: &SyntaxToken, b: &SyntaxToken) -> bool {
    names(a, vlie_parser::identifier_name(b.text()))
}

/// Every inferable body of `file`, which every request that reads what a
/// name resolves to searches: its functions, constructors, property values,
/// accessors and class initializations at any depth, those of the anonymous
/// and local classes a body declares, its Java field initializers and its
/// annotations' element values (ADR-0766).
pub(crate) fn file_bodies<'db>(db: &'db dyn Db, file: SourceFile) -> Vec<FunctionLoc<'db>> {
    let mut out = vlie_hir::file_functions(db, file);
    if file.language(db) == vlie_common::Language::KotlinScript {
        out.push(FunctionLoc::script(db, file.file_id(db)));
    }
    out.extend(vlie_hir::file_field_initializers(db, file));
    out.extend(vlie_hir::file_annotation_bodies(db, file));
    out
}

/// The local variable or parameter whose own name `token` is.
fn local_declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let range = token.text_range();
    let mut best = None;
    for func in file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        // A binding lowered from a raw token, such as a for-each variable,
        // has no syntax pointer, only the range of its name.
        if let Some((binding, _)) = body
            .source_map
            .binding_names
            .iter()
            .find(|(binding, name)| {
                name.contains_range(range) && names(token, &body.body.bindings[*binding].name)
            })
        {
            return Some(DefKind::Local {
                body_owner: func,
                binding,
            });
        }
        for (binding, ptr) in body.source_map.binding_map_back.iter() {
            let Some(ptr) = ptr else { continue };
            if !ptr.range.contains_range(range) || !names(token, &body.body.bindings[binding].name)
            {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|(p, _): &(vlie_hir::CstPtr, _)| ptr.range.len() < p.range.len())
            {
                best = Some((
                    ptr.clone(),
                    DefKind::Local {
                        body_owner: func,
                        binding,
                    },
                ));
            }
        }
    }
    let (declarator, kind) = best?;
    // The binding's syntax covers its type and initializer too: only its
    // first identifier with the name is the declared name. The pointer
    // names the node, where the range alone can cover just a token, as a
    // Kotlin destructuring component's does.
    let source = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(source.green().clone());
    let spellings = crate::spelling::Spellings::of(db, &kind)?;
    let declared = declarator.to_node(&root).and_then(|node| {
        crate::spelling::name_token(&node, &spellings, crate::spelling::NameRole::Declaration)
    })?;
    (declared.text_range() == range).then_some(kind)
}

/// Where each declaration node of `file`'s expanded tree lies, in collector
/// order, so the span of `FileAstId` `n` is at index `n`. It holds ranges
/// and kinds and no syntax node, because a node can't cross a query
/// boundary, and [`declaration_node_at`] finds the node again. A lookup by
/// id or by position then walks the file once per revision, where walking
/// it for each lookup made a request over every declaration quadratic
/// (BUG-0906).
#[salsa::tracked(returns(clone))]
pub(crate) fn declaration_spans(db: &dyn Db, file: SourceFile) -> Arc<[(TextRange, SyntaxKind)]> {
    let parse = vlie_parser::queries::expanded_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    declaration_nodes(&root, file.language(db))
        .iter()
        .map(|node| (node.text_range(), node.kind()))
        .collect()
}

/// The declaration node `span`, one of [`declaration_spans`], names in
/// `root`, the expanded tree of the file the span came from.
pub(crate) fn declaration_node_at(
    root: &SyntaxNode,
    (range, kind): (TextRange, SyntaxKind),
) -> Option<SyntaxNode> {
    let start = match root.covering_element(range) {
        rowan::NodeOrToken::Node(node) => node,
        rowan::NodeOrToken::Token(token) => token.parent()?,
    };
    start
        .ancestors()
        .find(|node| node.kind() == kind && node.text_range() == range)
}

/// The declaration whose own name `token` is, with its location, which names
/// the file that declares `file`'s contents as every declaration's does.
pub(crate) fn declaration_named(
    db: &dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<(vlie_def::SourceLocation, SyntaxNode)> {
    let spans = declaration_spans(db, file);
    let (index, &span) = spans
        .iter()
        .enumerate()
        .filter(|(_, (range, _))| range.contains_range(token.text_range()))
        .min_by_key(|(_, (range, _))| range.len())?;
    let parse = vlie_parser::queries::expanded_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let declaration = declaration_node_at(&root, span)?;
    // The declarators of a Java field share its declaration node, and each
    // takes the next id.
    let names_it = |node: &SyntaxNode| {
        header_name(node).is_some_and(|name| name.text_range() == token.text_range())
    };
    let nth = if declaration.kind() == SyntaxKind::FIELD_DECL {
        declaration
            .children()
            .filter(|c| c.kind() == SyntaxKind::DECLARATOR)
            .position(|declarator| names_it(&declarator))?
    } else if names_it(&declaration) {
        0
    } else {
        return None;
    };
    let location = vlie_def::SourceLocation {
        file: vlie_salsa::declaring_file(db, file.file_id(db)),
        ast_id: vlie_def::FileAstId(u32::try_from(index + nth).ok()?),
    };
    Some((location, declaration))
}

/// A member of an anonymous expression is absent from the file's item tree.
fn anonymous_member_declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let declaration = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::METHOD_DECL | SyntaxKind::KT_FUN_DECL | SyntaxKind::KT_PROPERTY_DECL
        )
    })?;
    let body = declaration.parent()?;
    if !matches!(
        body.kind(),
        SyntaxKind::CLASS_BODY | SyntaxKind::KT_CLASS_BODY
    ) || !body.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            SyntaxKind::NEW_EXPR | SyntaxKind::KT_OBJECT_LITERAL
        )
    }) || header_name(&declaration)?.text_range() != token.text_range()
    {
        return None;
    }
    let owner = crate::hierarchy::anonymous_at(db, file, token.text_range().start())?;
    let (_, members) = crate::hierarchy::body_class_members(db, owner)?;
    let (index, _) = members
        .into_iter()
        .find(|(_, node)| node.text_range() == declaration.text_range())?;
    let member = vlie_hir::MemberId::new(owner, index);
    Some(if declaration.kind() == SyntaxKind::KT_PROPERTY_DECL {
        DefKind::Property(member)
    } else {
        DefKind::Function(member)
    })
}

/// The type or member declaration whose own name `token` is. A Kotlin
/// top-level function or property is a member of its file's facade class
/// (SPC-0600).
pub(crate) fn declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    if let Some(member) = header_parameter_declared_here(db, file, token) {
        return Some(member);
    }
    let (location, declaration) = declaration_named(db, file, token)?;
    declared_at(db, file, &location, &declaration)
}

/// The type or member the node `declaration`, whose location is `location`,
/// declares.
pub(crate) fn declared_at<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    location: &vlie_def::SourceLocation,
    declaration: &SyntaxNode,
) -> Option<DefKind<'db>> {
    let declares = |found: Option<vlie_def::SourceLocation>| found.as_ref() == Some(location);
    let view = symbol_view(db, file);
    if is_type_declaration(declaration.kind()) {
        let tid = source_type(db, file, declaration)?;
        return declares(type_decl(db, view, tid).source_location(db))
            .then_some(DefKind::Type(tid));
    }
    if declaration.kind() == SyntaxKind::KT_TYPEALIAS_DECL {
        let owner = declaration
            .ancestors()
            .skip(1)
            .find(|node| is_type_declaration(node.kind()));
        let owner = match owner {
            Some(class) => Some(source_type(db, file, &class)?),
            None => None,
        };
        return vlie_def::source_alias_at(db, location.file, owner, location.ast_id)
            .map(DefKind::TypeAlias);
    }
    let class = declaration
        .ancestors()
        .skip(1)
        .find(|n| is_type_declaration(n.kind()));
    let owner = match class {
        Some(class) => source_type(db, file, &class)?,
        None => vlie_def::source_facade(db, file)?,
    };
    let members = type_decl(db, view, owner).members(db);
    let member = members
        .iter()
        .find(|m| declares(m.source_location.clone()))?;
    Some(crate::symbol::member_symbol(owner, member))
}

/// Every type and member declaration of `file` by the range of its name, as
/// [`declared_here`] finds one, in one walk over the file.
pub(crate) fn declared_names<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> FxHashMap<TextRange, DefKind<'db>> {
    let parse = vlie_parser::queries::expanded_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let nodes = vlie_def::declaration_nodes(&root, file.language(db));
    let view = symbol_view(db, file);
    let here = vlie_salsa::declaring_file(db, file.file_id(db));
    let mut out = FxHashMap::default();
    let mut owners = Vec::new();
    for (index, node) in nodes.iter().enumerate() {
        if node.kind() == SyntaxKind::KT_TYPEALIAS_DECL {
            let location = vlie_def::SourceLocation {
                file: here,
                ast_id: vlie_def::FileAstId(index as u32),
            };
            if let Some(name) = header_name(node)
                && let Some(symbol) = declared_at(db, file, &location, node)
            {
                out.insert(name.text_range(), symbol);
            }
            continue;
        }
        if !is_type_declaration(node.kind()) {
            continue;
        }
        let Some(tid) = source_type(db, file, node) else {
            continue;
        };
        let declares = type_decl(db, view, tid)
            .source_location(db)
            .is_some_and(|l| l.file == here && l.ast_id.0 as usize == index);
        if declares {
            if let Some(name) = header_name(node) {
                out.insert(name.text_range(), DefKind::Type(tid));
            }
            owners.push((tid, Some(node)));
        }
    }
    owners.extend(vlie_def::source_facade(db, file).map(|facade| (facade, None)));
    for (owner, class) in owners {
        let parameters: Vec<SyntaxToken> = class
            .into_iter()
            .flat_map(header_parameters)
            .filter_map(|parameter| header_name(&parameter))
            .collect();
        for member in type_decl(db, view, owner).members(db).iter() {
            let stored = matches!(
                member.kind,
                vlie_def::MemberDeclKind::Field { .. } | vlie_def::MemberDeclKind::Property { .. }
            );
            let parameter = parameters
                .iter()
                .find(|token| stored && names(token, member.name.as_str()));
            let name = parameter.cloned().or_else(|| {
                let location = member.source_location.as_ref().filter(|l| l.file == here)?;
                let node = nodes.get(location.ast_id.0 as usize)?;
                // A member a class implies shares its location or its
                // parameter's, and has no name of its own.
                (!is_type_declaration(node.kind()) && node.kind() != SyntaxKind::KT_CLASS_PARAM)
                    .then(|| crate::structure::name_token(node, member.name.as_str()))?
            });
            if let Some(name) = name {
                out.entry(name.text_range())
                    .or_insert_with(|| crate::symbol::member_symbol(owner, member));
            }
        }
    }
    out
}

/// The member a header parameter declares, when `token` is its name: a
/// record component's field, which stands for the component as its accessor
/// and canonical parameter do (JLS 8.10.3), or the property of a Kotlin
/// primary constructor's `val` or `var` parameter. Neither has a declaration
/// node of its own.
fn header_parameter_declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let parameter = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::RECORD_COMPONENT | SyntaxKind::KT_CLASS_PARAM
        )
    })?;
    if header_name(&parameter)?.text_range() != token.text_range() {
        return None;
    }
    let class = parameter
        .ancestors()
        .find(|n| is_type_declaration(n.kind()))?;
    if !header_parameters(&class).any(|p| p == parameter) {
        return None;
    }
    let owner = source_type(db, file, &class)?;
    let members = type_decl(db, symbol_view(db, file), owner).members(db);
    let member = members.iter().find(|m| {
        names(token, m.name.as_str())
            && matches!(
                m.kind,
                vlie_def::MemberDeclKind::Field { .. } | vlie_def::MemberDeclKind::Property { .. }
            )
    })?;
    let id = vlie_hir::MemberId {
        owner,
        index: member.member_index,
    };
    Some(match member.kind {
        vlie_def::MemberDeclKind::Property { .. } => DefKind::Property(id),
        _ => DefKind::Field(id),
    })
}

pub(crate) fn is_type_declaration(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
            | SyntaxKind::ANNOTATION_DECL
            | SyntaxKind::KT_CLASS_DECL
            | SyntaxKind::KT_OBJECT_DECL
    )
}

/// The type a class declaration of `file` declares, named by the file's
/// package and the names of the classes around it.
pub(crate) fn source_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    declaration: &SyntaxNode,
) -> Option<TypeId<'db>> {
    let mut class_path: Vec<smol_str::SmolStr> = declaration
        .ancestors()
        .filter(|n| is_type_declaration(n.kind()))
        .map(|n| type_name(&n))
        .collect::<Option<_>>()?;
    class_path.reverse();
    let fqn = vlie_salsa::FqName::new(file_package(db, file), class_path.into_boxed_slice());
    Some(TypeId::new(
        db,
        vlie_salsa::DeclOrigin::Source(file.file_id(db)),
        fqn,
    ))
}

/// The name a type declaration declares: its own, or `Companion` for a
/// Kotlin companion object declared without one, the name Kotlin and the
/// item tree give it.
fn type_name(declaration: &SyntaxNode) -> Option<smol_str::SmolStr> {
    if let Some(name) = header_name(declaration) {
        return Some(name.text().into());
    }
    let companion = declaration.kind() == SyntaxKind::KT_OBJECT_DECL
        && declaration
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_MODIFIER_LIST)
            .flat_map(|list| list.descendants_with_tokens())
            .any(|t| t.as_token().is_some_and(|t| t.text() == "companion"));
    companion.then(|| "Companion".into())
}

/// The package `file` declares, dotted.
pub(crate) fn file_package(db: &dyn Db, file: SourceFile) -> smol_str::SmolStr {
    let tree = vlie_def::queries::item_tree(db, file);
    match &tree.package {
        Some(package) => package
            .segments()
            .iter()
            .map(|name| name.as_str())
            .collect::<Vec<_>>()
            .join(".")
            .into(),
        None => smol_str::SmolStr::default(),
    }
}

/// The declaration of `tid` as `view` reads it: a request about a document
/// reads a library class as that document's compilation does, whose copy
/// its member indices count (ADR-0620), and a request no document makes
/// reads [`vlie_def::ClassViewKey::POOL`].
pub(crate) fn type_decl<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    tid: TypeId<'db>,
) -> std::sync::Arc<vlie_def::TypeDecl> {
    vlie_def::type_decl_in(db, view, tid)
}

/// The view `file`'s own analysis reads in (ADR-0620, ADR-0679): its
/// compilation's library copies, and Kotlin source through its JVM
/// projection when `file` is Java. What inference resolved in `file`, and
/// the members a completion in it lists, have member indices of this view.
pub(crate) fn view_of(db: &dyn Db, file: SourceFile) -> vlie_def::ClassViewKey<'_> {
    vlie_def::ClassViewKey::of_file(db, file.file_id(db))
}

/// The view a request about `file` reads a symbol in: its compilation's
/// library copies, with each source file as its language declares it.
/// Editor features use this view for symbols normalized to their declared
/// form, including Kotlin members resolved through their JVM projections.
pub fn symbol_view(db: &dyn Db, file: SourceFile) -> vlie_def::ClassViewKey<'_> {
    view_of(db, file).declared()
}

/// The name a declaration declares: the token of its own `NAME` node, or
/// else its first identifier outside its type references, annotations and
/// body. The `NAME` node comes first because the parser keeps a contextual
/// keyword such as `record` as an identifier ahead of the name.
pub(crate) fn header_name(node: &SyntaxNode) -> Option<SyntaxToken> {
    if let Some(name) = node.children().find(|c| c.kind() == SyntaxKind::NAME) {
        return name
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|t| !t.kind().is_trivia());
    }
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(child) if child != *node => {
                if matches!(
                    child.kind(),
                    SyntaxKind::BLOCK
                        | SyntaxKind::BLOCK_STUB
                        | SyntaxKind::KT_BLOCK
                        | SyntaxKind::CLASS_BODY
                        | SyntaxKind::ENUM_BODY
                        | SyntaxKind::KT_CLASS_BODY
                        | SyntaxKind::CLASS_TYPE
                        | SyntaxKind::PRIMITIVE_TYPE
                        | SyntaxKind::ARRAY_TYPE
                        | SyntaxKind::KT_USER_TYPE
                        | SyntaxKind::KT_MODIFIER_LIST
                        | SyntaxKind::MODIFIER_LIST
                        | SyntaxKind::KT_ANNOTATION
                        | SyntaxKind::ANNOTATION
                        // `<T> void take()` and `fun <T> put()` declare
                        // their type parameters before the name.
                        | SyntaxKind::TYPE_PARAM_LIST
                        | SyntaxKind::KT_TYPE_PARAM_LIST
                        // A parameter is named after its declaration, and a
                        // constructor that has no name of its own would
                        // otherwise take its first parameter's.
                        | SyntaxKind::PARAM_LIST
                        | SyntaxKind::KT_PARAM_LIST
                        | SyntaxKind::KT_CLASS_PARAM_LIST
                ) {
                    walk.skip_subtree();
                }
            }
            rowan::NodeOrToken::Token(token) if token.kind() == SyntaxKind::IDENT => {
                return Some(token);
            }
            _ => {}
        }
    }
    None
}

/// Which inference symbols a body lookup returns.
#[derive(Copy, Clone)]
enum BodyLookup {
    /// What the name resolves to, in the declared view.
    Declared,
    /// The candidates of a call that selects none of them, or else what
    /// [`BodyLookup::Declared`] returns.
    Overloads,
    /// What the name resolves to, in the caller's analysis view.
    Projected,
}

/// The inferred symbol in the caller's analysis view, for rendering its
/// signature with the projected JVM name and parameters.
pub(crate) fn projected_in_body<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    in_body(db, file, token, BodyLookup::Projected)
        .into_iter()
        .next()
}

/// The definitions inference recorded for the innermost expression around
/// `token` that `token` names, in the body that holds it, as `lookup` selects
/// them.
fn in_body<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
    lookup: BodyLookup,
) -> Vec<DefKind<'db>> {
    let range = token.text_range();
    let mut best: Option<(TextRange, FunctionLoc<'_>, ExprId<'_>)> = None;
    for func in file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        for (ptr, &expr) in body.source_map.expr_map.iter() {
            if ptr.range.contains_range(range)
                && best
                    .as_ref()
                    .is_none_or(|(r, _, _)| ptr.range.len() < r.len())
            {
                best = Some((ptr.range, func, expr));
            }
        }
    }
    let mut found = Vec::new();
    let (Some((_, func, _)), Some(root)) = (best, token.parent_ancestors().last()) else {
        return found;
    };
    let body = vlie_hir::function_body(db, func);
    let inference = vlie_infer::inference(db, func);
    let view = view_of(db, file);
    let mut around: Vec<_> = body
        .source_map
        .expr_map
        .iter()
        .filter(|(ptr, _)| ptr.range.contains_range(range))
        .map(|(ptr, &expr)| (ptr.clone(), expr))
        .collect();
    around.sort_by_key(|(ptr, _)| ptr.range.len());
    // A label names a parameter of the call around it and nothing else.
    if crate::argument_labels::is_label(token) {
        return around
            .iter()
            .flat_map(|&(_, expr)| {
                crate::argument_labels::call_labels(db, view, &body, &inference, expr, &root)
            })
            .find(|(label, _)| label == token)
            .map(|(_, symbol)| symbol)
            .into_iter()
            .collect();
    }
    for (ptr, expr) in around {
        let Some(node) = ptr.to_node(&root) else {
            continue;
        };
        let resolved = crate::spelling::raw_resolutions(&body.body, &inference, expr);
        if let Some((alias, used)) =
            crate::spelling::expression_alias(db, file, func, &body.body, &resolved, expr, || {
                Some(node.clone())
            })
            && used == *token
        {
            return vec![alias];
        }
        // Only the definition the token names, picked as find references
        // picks it (ADR-0463): a call's resolution is the callee's, a click
        // on an argument isn't the callee, and a `new` expression names its
        // constructor.
        let names_token = |symbol: &DefKind<'db>| {
            if matches!(symbol, DefKind::Constructor(_))
                && (matches!(token.kind(), SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW)
                    && node.kind() == SyntaxKind::CALL_EXPR
                    && node
                        .first_child()
                        .is_some_and(|callee| callee.text_range().contains_range(range))
                    || matches!(
                        token.kind(),
                        SyntaxKind::KT_THIS_KW | SyntaxKind::KT_SUPER_KW
                    ) && node.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)
            {
                return true;
            }
            crate::spelling::Spellings::of_in(db, view.declared(), symbol)
                .and_then(|spellings| crate::spelling::use_token(&node, &spellings))
                .is_some_and(|used| used.token() == token)
        };
        // Whether the token is the operator that calls `symbol`, which an
        // operand spelled like the function isn't.
        let called_by_token = |symbol: &DefKind<'db>| {
            crate::spelling::Spellings::of_in(db, view.declared(), symbol)
                .and_then(|spellings| crate::spelling::operator_use(&node, &spellings))
                .is_some_and(|operator| operator == *token)
        };
        // The symbols among `resolved` that `names` accepts, each once, as
        // `lookup` returns them.
        let named_here = |resolved: Vec<DefKind<'db>>, names: &dyn Fn(&DefKind<'db>) -> bool| {
            let mut named = Vec::new();
            for raw in resolved {
                let symbol = crate::spelling::declared(db, view, &raw);
                if !names(&symbol) {
                    continue;
                }
                let shown = if matches!(lookup, BodyLookup::Projected) {
                    raw
                } else {
                    symbol
                };
                if !named.contains(&shown) {
                    named.push(shown);
                }
            }
            named
        };
        if matches!(lookup, BodyLookup::Overloads) {
            // A safe call's candidates are those of the call inside it.
            let call = crate::spelling::naming_expr(&body.body, expr);
            let candidates = inference.call_candidates(call);
            found = named_here(
                candidates.iter().map(|def| def.kind).collect(),
                &names_token,
            );
        }
        if found.is_empty() {
            found = named_here(resolved, &names_token);
        }
        // The `[` of `a[i] += v` calls `get` and then `set`, and leads to the
        // first, which the resolutions above hold.
        if found.is_empty() {
            found = named_here(
                inference
                    .operator_resolutions_of(expr)
                    .map(|def| def.kind)
                    .collect(),
                &called_by_token,
            );
            found.truncate(1);
        }
        if !found.is_empty() {
            break;
        }
    }
    found
}

/// The syntax declaration of an anonymous method or property, in collector order.
pub(crate) fn anonymous_member_node(
    db: &dyn Db,
    member: vlie_hir::MemberId<'_>,
) -> Option<(FileId, SyntaxNode)> {
    let (file, members) = crate::hierarchy::body_class_members(db, member.owner)?;
    let (_, node) = members
        .into_iter()
        .find(|(index, _)| *index == member.index)?;
    Some((file, node))
}

/// The declaration of a member whose owner is inside a body.
pub(crate) fn body_member_item(
    db: &dyn Db,
    member: vlie_hir::MemberId<'_>,
) -> Option<vlie_def::MemberItem> {
    vlie_hir::local_or_anon_members(db, member.owner)?
        .get(member.index as usize)
        .cloned()
}

/// The name source code spells `kind` with: a constructor is spelled with
/// its class's name. A library member's index counts the members of the
/// copy `view` reads.
pub(crate) fn def_name<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    kind: &DefKind<'db>,
) -> Option<smol_str::SmolStr> {
    match kind {
        DefKind::TypeAlias(loc) => vlie_def::type_alias_name(db, view, *loc),
        DefKind::Package(name) => name.text(db).rsplit('.').next().map(Into::into),
        DefKind::Type(tid) => tid.fqn(db).class_path.last().cloned(),
        DefKind::Constructor(member) => member.owner.fqn(db).class_path.last().cloned(),
        DefKind::Function(member) | DefKind::Field(member) | DefKind::Property(member) => {
            if let Some(item) = body_member_item(db, *member) {
                return match item {
                    vlie_def::MemberItem::Method(m) => Some(m.name.as_str().into()),
                    vlie_def::MemberItem::Property(p) => Some(p.name.as_str().into()),
                    vlie_def::MemberItem::Field(f) => Some(f.name.as_str().into()),
                    _ => None,
                };
            }
            let found = type_decl(db, view, member.owner).member(db, member.index)?;
            Some(found.name.as_str().into())
        }
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            Some(body.body.bindings[*binding].name.clone())
        }
        _ => None,
    }
}

/// Where the type or member `kind` is declared, or `None` for a local or a
/// library declaration. A source declaration has one copy, so no view
/// changes the answer.
pub(crate) fn def_location(db: &dyn Db, kind: &DefKind<'_>) -> Option<vlie_def::SourceLocation> {
    let pool = vlie_def::ClassViewKey::POOL;
    match kind {
        DefKind::TypeAlias(loc) => {
            let (file, alias) = vlie_def::source_alias_item(db, *loc)?;
            Some(vlie_def::SourceLocation {
                file,
                ast_id: alias.ast_id,
            })
        }
        DefKind::Type(tid) => type_decl(db, pool, *tid).source_location(db),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            type_decl(db, pool, member.owner)
                .member(db, member.index)?
                .source_location
        }
        _ => None,
    }
}

/// The source declaration of `kind`, or `None` for a library declaration.
pub(crate) fn def_target(db: &dyn Db, kind: &DefKind<'_>) -> Option<NavTarget> {
    match kind {
        // A class declared in a body has no item: its declaration, or an
        // anonymous class's `new` expression, is read from the body.
        DefKind::Type(tid)
            if matches!(
                tid.origin(db),
                vlie_salsa::DeclOrigin::Anonymous { .. } | vlie_salsa::DeclOrigin::Local { .. }
            ) =>
        {
            crate::hierarchy::body_class_target(db, *tid)
        }
        // Nor do its members have an item: each is the child of its class
        // body at the member's index.
        DefKind::Function(member) | DefKind::Property(member)
            if matches!(
                member.owner.origin(db),
                vlie_salsa::DeclOrigin::Anonymous { .. } | vlie_salsa::DeclOrigin::Local { .. }
            ) =>
        {
            let (file, node) = anonymous_member_node(db, *member)?;
            Some(NavTarget {
                file,
                full_range: node.text_range(),
                focus_range: header_name(&node)?.text_range(),
            })
        }
        DefKind::Type(_)
        | DefKind::TypeAlias(_)
        | DefKind::Function(_)
        | DefKind::Field(_)
        | DefKind::Property(_)
        | DefKind::Constructor(_) => {
            let location = def_location(db, kind)?;
            if let DefKind::Field(member) | DefKind::Function(member) | DefKind::Property(member) =
                kind
                && let Some(target) = header_parameter_target(db, *member, &location)
            {
                return Some(target);
            }
            location_target(db, location.file, location.ast_id)
        }
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            // A binding lowered from a raw token, such as a for-each
            // variable, has only the range of its name.
            let Some(ptr) = body
                .source_map
                .binding_map_back
                .get(*binding)
                .cloned()
                .flatten()
            else {
                let name = *body.source_map.binding_names.get(*binding)?;
                return Some(NavTarget {
                    file: body_owner.file(db),
                    full_range: name,
                    focus_range: name,
                });
            };
            let source = db.lookup_file(body_owner.file(db))?;
            let parse = vlie_parser::queries::full_cst(db, source);
            let root = SyntaxNode::new_root(parse.green().clone());
            let node = ptr.to_node(&root)?;
            let spellings = crate::spelling::Spellings::of(db, kind)?;
            let focus = crate::spelling::name_token(
                &node,
                &spellings,
                crate::spelling::NameRole::Declaration,
            )?;
            Some(NavTarget {
                file: body_owner.file(db),
                full_range: crate::structure::declaration_range(&node),
                focus_range: focus.text_range(),
            })
        }
        DefKind::Package(_) => None,
        DefKind::TypeParam { owner, index } => {
            let location =
                type_decl(db, vlie_def::ClassViewKey::POOL, *owner).source_location(db)?;
            let class = declaration_node(db, location.file, location.ast_id)?;
            let parameter = type_parameters(&class).nth(usize::from(*index))?;
            Some(NavTarget {
                file: location.file,
                full_range: parameter.text_range(),
                focus_range: header_name(&parameter)?.text_range(),
            })
        }
    }
}

/// The header parameter that declares `member`: the record component of a
/// record's implied field or accessor (JLS 8.10.3), or the `val` or `var`
/// parameter of a Kotlin primary constructor that declares a property. Those
/// members share their class's location, so without this they would lead to
/// the class's name.
fn header_parameter_target(
    db: &dyn Db,
    member: vlie_hir::MemberId<'_>,
    location: &vlie_def::SourceLocation,
) -> Option<NavTarget> {
    let parameter = header_parameter(db, member, location)?;
    Some(NavTarget {
        file: location.file,
        full_range: crate::structure::declaration_range(&parameter),
        focus_range: header_name(&parameter)?.text_range(),
    })
}

/// The header parameter node that declares `member`, as
/// [`header_parameter_target`] describes it.
pub(crate) fn header_parameter(
    db: &dyn Db,
    member: vlie_hir::MemberId<'_>,
    location: &vlie_def::SourceLocation,
) -> Option<SyntaxNode> {
    let node = declaration_node(db, location.file, location.ast_id)?;
    // A header parameter is source, which has one copy, so no view changes it.
    let decl = type_decl(db, vlie_def::ClassViewKey::POOL, member.owner);
    let found = decl.member(db, member.index)?;
    let implied = match (node.kind(), &found.kind) {
        (SyntaxKind::RECORD_DECL, vlie_def::MemberDeclKind::Field { .. }) => true,
        (SyntaxKind::RECORD_DECL, vlie_def::MemberDeclKind::Method { .. }) => {
            decl.member_param_count(db, member.index) == Some(0)
        }
        (SyntaxKind::KT_CLASS_DECL, vlie_def::MemberDeclKind::Property { .. }) => true,
        _ => false,
    };
    if !implied {
        return None;
    }
    header_parameters(&node)
        .find(|p| header_name(p).is_some_and(|name| names(&name, found.name.as_str())))
}

/// The parameters a class header lists, in order: a record's components or
/// the parameters of a Kotlin primary constructor that declare properties.
pub(crate) fn header_parameters(class: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    let primary = class
        .children()
        .filter(|c| c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR);
    class
        .children()
        .chain(primary.flat_map(|c| c.children()))
        .filter(|c| {
            matches!(
                c.kind(),
                SyntaxKind::PARAM_LIST | SyntaxKind::KT_CLASS_PARAM_LIST
            )
        })
        .flat_map(|list| list.children())
        .filter(|c| {
            c.kind() == SyntaxKind::RECORD_COMPONENT
                || (c.kind() == SyntaxKind::KT_CLASS_PARAM && declares_property(c))
        })
}

/// The property a Kotlin class's initialization body declares as a binding,
/// when `symbol` is that binding: a property declared in the class body or by
/// a `val` or `var` parameter of the primary constructor. The body sees such a
/// property as a local, but every other body names it by the class's member,
/// so a request that compares symbols reads this one. Any other symbol,
/// a constructor parameter that declares none or a local of an `init` block,
/// is its own.
pub(crate) fn class_property<'db>(db: &'db dyn Db, symbol: DefKind<'db>) -> DefKind<'db> {
    let DefKind::Local {
        body_owner,
        binding,
    } = symbol
    else {
        return symbol;
    };
    let class_init = if let Some(step) = body_owner.inner_step(db) {
        step.member == vlie_hir::InnerMember::ClassInit
    } else {
        body_owner.owner(db) == vlie_hir::BodyOwner::ClassInit
    };
    if !class_init {
        return symbol;
    }
    declared_property(db, body_owner, binding).unwrap_or(symbol)
}

fn declared_property<'db>(
    db: &'db dyn Db,
    body_owner: FunctionLoc<'db>,
    binding: vlie_hir::BindingId<'db>,
) -> Option<DefKind<'db>> {
    let body = vlie_hir::function_body(db, body_owner);
    let ptr = body.source_map.binding_map_back.get(binding)?.clone()?;
    let source = db.lookup_file(body_owner.file(db))?;
    let root = SyntaxNode::new_root(vlie_parser::queries::full_cst(db, source).green().clone());
    let node = ptr.to_node(&root)?;
    let declares = match node.kind() {
        SyntaxKind::KT_PROPERTY_DECL => node
            .parent()
            .is_some_and(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY),
        SyntaxKind::KT_CLASS_PARAM => declares_property(&node),
        _ => false,
    };
    if !declares {
        return None;
    }
    if body_owner.inner_step(db).is_some() {
        return anonymous_member_declared_here(db, source, &header_name(&node)?);
    }
    let tree = vlie_def::queries::item_tree(db, source);
    let fqn = vlie_def::compute_fqn(body_owner.file(db), tree, body_owner.item_loc(db)?);
    vlie_def::class_item_for_fqn(tree, &fqn)?;
    let owner =
        vlie_salsa::TypeId::new(db, vlie_salsa::DeclOrigin::Source(body_owner.file(db)), fqn);
    let name = &body.body.bindings[binding].name;
    type_decl(db, vlie_def::ClassViewKey::POOL, owner)
        .members(db)
        .iter()
        .find(|member| {
            member.name.as_str() == name.as_str()
                && matches!(member.kind, vlie_def::MemberDeclKind::Property { .. })
                && declared_by(db, member, &node)
        })
        .map(|member| crate::symbol::member_symbol(owner, member))
}

/// Whether the property `member` is the one `node` declares: a property
/// declaration is its own member's location, and a header parameter shares its
/// class's, so a member extension property of the same name is not it.
fn declared_by(db: &dyn Db, member: &vlie_def::MemberDecl, node: &SyntaxNode) -> bool {
    let Some(location) = member.source_location.as_ref() else {
        return false;
    };
    let Some(declaration) = declaration_node(db, location.file, location.ast_id) else {
        return false;
    };
    match node.kind() {
        SyntaxKind::KT_PROPERTY_DECL => declaration.text_range() == node.text_range(),
        _ => declaration.kind() != SyntaxKind::KT_PROPERTY_DECL,
    }
}

/// Whether a Kotlin class parameter declares a property, by `val` or `var`.
fn declares_property(parameter: &SyntaxNode) -> bool {
    parameter
        .children_with_tokens()
        .any(|t| matches!(t.kind(), SyntaxKind::KT_VAL_KW | SyntaxKind::KT_VAR_KW))
}

/// The declaration node `ast_id` names in `file`'s expanded tree.
pub(crate) fn declaration_node(
    db: &dyn Db,
    file: FileId,
    ast_id: vlie_def::FileAstId,
) -> Option<SyntaxNode> {
    let source = db.lookup_file(file)?;
    let span = *declaration_spans(db, source).get(ast_id.0 as usize)?;
    let parse = vlie_parser::queries::expanded_cst(db, source);
    let root = SyntaxNode::new_root(parse.green().clone());
    declaration_node_at(&root, span)
}

/// The declaration node `ast_id` names in `file`, with its own name as the
/// focus. An unnamed primary constructor shares its class's name.
pub(crate) fn location_target(
    db: &dyn Db,
    file: FileId,
    ast_id: vlie_def::FileAstId,
) -> Option<NavTarget> {
    let node = &declaration_node(db, file, ast_id)?;
    let full_range = crate::structure::declaration_range(node);
    if node.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR
        && header_name(node).is_none()
        && let Some(name) = node.parent().and_then(|class| header_name(&class))
    {
        let focus_range = name.text_range();
        return Some(NavTarget {
            file,
            full_range: TextRange::new(focus_range.start(), full_range.end()),
            focus_range,
        });
    }
    let focus = if node.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR {
        node.children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .find(|token| token.text() == "constructor")
    } else {
        header_name(node).or_else(|| {
            // An unnamed companion object is named by its `object` keyword.
            node.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|token| node.kind() == SyntaxKind::KT_OBJECT_DECL && token.text() == "object")
        })
    };
    Some(NavTarget {
        file,
        full_range,
        focus_range: focus.map_or(node.text_range(), |t| t.text_range()),
    })
}

/// A package declaration, type reference or import.
pub(crate) fn is_qualified_name(kind: SyntaxKind) -> bool {
    is_name_reference(kind)
        || matches!(
            kind,
            SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE
        )
}

/// Resolve the same prefix at the cursor and in the reference index.
/// In `a.b.C`, the segment `b` names `a.b`, not every package ending in `b`.
pub(crate) fn qualified_symbol<'db>(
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
            let name = vlie_parser::identifier_name(name.text());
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
                .map(|t| vlie_def::Name::new(vlie_parser::identifier_name(t.text())))
                .collect::<Vec<_>>(),
            vlie_def::Name::new(vlie_parser::identifier_name(name.text())),
        );
        let from = file.file_id(db);
        let imports = vlie_resolve::file_import_map(db, file);
        let enclosing = if enclosing.is_empty() {
            Vec::new()
        } else {
            let class = vlie_resolve::class_on_path(db, &imports, enclosing);
            vlie_def::class_and_enclosing(db, class)
        };
        let shadowed = qualifier.is_empty()
            && name.parent_ancestors().any(|scope| {
                type_parameters(&scope)
                    .any(|param| header_name(&param).is_some_and(|param| same_name(&param, name)))
            });
        if !shadowed
            && let Some(alias) = vlie_def::type_alias_in_scope(db, from, &enclosing, &reference)
        {
            return Some(alias_symbol(db, alias));
        }
    }
    if !declaration && let Some(tid) = resolve_segments(db, file, prefix, enclosing) {
        return Some(DefKind::Type(tid));
    }
    let package = prefix
        .iter()
        .map(|t| t.text())
        .collect::<Vec<_>>()
        .join(".");
    if !declaration && !vlie_def::package_exists(db, &package) {
        return None;
    }
    Some(DefKind::Package(vlie_salsa::Name::new(
        db,
        smol_str::SmolStr::from(package),
    )))
}

fn in_header<'db>(db: &'db dyn Db, file: SourceFile, token: &SyntaxToken) -> Option<DefKind<'db>> {
    let outer = token
        .parent_ancestors()
        .take_while(|n| !is_type_arguments(n.kind()))
        .filter(|n| is_qualified_name(n.kind()))
        .last()?;
    let segments = name_segments(&outer);
    let end = segments.iter().position(|t| t == token)?;
    qualified_symbol(
        db,
        file,
        outer.kind(),
        &segments[..=end],
        &enclosing_class_path(token),
    )
}

pub(crate) fn is_type_arguments(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::TYPE_ARG_LIST | SyntaxKind::KT_TYPE_ARG_LIST
    )
}

/// The identifiers of the qualified name `reference` spells, leaving out
/// the names in its type arguments. One walk over the tree skips each type
/// argument list whole, so a long chain costs time in proportion to its
/// length.
pub(crate) fn name_segments(reference: &SyntaxNode) -> Vec<SyntaxToken> {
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

/// Whether nodes of `kind` spell a qualified name that names a type: a
/// type reference or an import.
pub(crate) fn is_name_reference(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_TYPE
            | SyntaxKind::KT_USER_TYPE
            | SyntaxKind::IMPORT_DECL
            | SyntaxKind::KT_IMPORT_DIRECTIVE
    )
}

/// The type the qualified name `segments` names, resolved in the scope of
/// the classes `enclosing` names.
pub(crate) fn resolve_segments<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    segments: &[SyntaxToken],
    enclosing: &[smol_str::SmolStr],
) -> Option<TypeId<'db>> {
    let (name, qualifier) = segments.split_last()?;
    let type_ref = TypeRef::Named {
        qualifier: qualifier
            .iter()
            .map(|t| vlie_def::Name::new(vlie_parser::identifier_name(t.text())))
            .collect(),
        name: vlie_def::Name::new(vlie_parser::identifier_name(name.text())),
        type_args: Box::new([]),
        qualifier_args: Box::new([]),
        // Nullability plays no part in resolving a name.
        nullable: vlie_types::Nullability::NotNull,
    };
    let imports = vlie_resolve::file_import_map(db, file);
    vlie_resolve::resolve_type_ref_to_id_in_class_scope(db, &imports, &type_ref, enclosing)
}

/// The names of the classes around `token`, outermost first.
pub(crate) fn enclosing_class_path(token: &SyntaxToken) -> Vec<smol_str::SmolStr> {
    let mut path: Vec<smol_str::SmolStr> = token
        .parent_ancestors()
        .filter(|n| is_type_declaration(n.kind()))
        .filter_map(|n| header_name(&n).map(|t| t.text().into()))
        .collect();
    path.reverse();
    path
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use vlie_common::Language;
    use vlie_salsa::TestDb;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        let start = text.match_indices(needle).nth(nth).unwrap().0;
        TextSize::from(start as u32)
    }

    fn target_text<'a>(text: &'a str, targets: &[Destination]) -> Vec<&'a str> {
        targets
            .iter()
            .map(|t| match t {
                Destination::Workspace(t) => &text[t.focus_range],
                Destination::Library(_) => "<library>",
            })
            .collect()
    }

    /// REQ-1449, ADR-0686: go to definition on a getter a processor plugin
    /// added lands on the field it was made from.
    #[test]
    fn a_plugin_getter_leads_to_its_field() {
        let text = "package p;\nimport lombok.Getter;\n@Getter\nclass Box {\n    private int size;\n    int f() { return getSize(); }\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        let sources = vlie_starlark::StarlarkHost::bundled_sources();
        let enable = std::iter::once(smol_str::SmolStr::new("lombok")).collect();
        let host = vlie_starlark::StarlarkHost::from_sources(&sources).unwrap();
        db.db_mut()
            .set_extension_host(std::sync::Arc::new(host), enable, Default::default());
        let found = definition(db.db(), file, at(text, "getSize", 0));
        assert_eq!(target_text(text, &found), ["size"], "{found:?}");
        assert!(matches!(
            crate::rename::prepare_rename(db.db(), file, at(text, "getSize", 0)),
            Err(crate::rename::RenameError::NotRenamable { .. })
        ));
    }

    /// Every declarator of a Java field is the symbol its uses name, not
    /// only the first.
    #[test]
    fn a_later_declarator_is_its_own_symbol() {
        let java = "package p;\nclass C {\n  int first, second;\n  int f() { return second; }\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(java);
        db.seal_workspace();
        let declared = symbol_at(db.db(), file, at(java, "second", 0));
        assert!(matches!(declared, Some(DefKind::Field(_))));
        assert!(declared == symbol_at(db.db(), file, at(java, "second", 1)));
        assert!(declared != symbol_at(db.db(), file, at(java, "first", 0)));
    }

    /// BUG-0941: a member of a companion object declared without a name is
    /// a member of `Companion`, which Kotlin and the item tree name it, so
    /// its declaration is its symbol.
    #[test]
    fn a_member_of_an_unnamed_companion_is_its_own_symbol() {
        let kt = "package p\nclass P {\n  companion object {\n    const val ID = 1\n    \
                  fun make() = 2\n  }\n  fun use() = P.make()\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/p/P.kt", kt, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        assert!(matches!(
            symbol_at(db.db(), file, at(kt, "ID", 0)),
            Some(DefKind::Property(_))
        ));
        let declared = symbol_at(db.db(), file, at(kt, "make", 0));
        assert!(matches!(declared, Some(DefKind::Function(_))));
        assert!(declared == symbol_at(db.db(), file, at(kt, "make", 1)));
    }

    /// BUG-0942: a Kotlin destructured variable is a symbol at its own name,
    /// the same one its uses name.
    #[test]
    fn a_destructured_variable_is_its_own_symbol() {
        let kt = "package p\nclass Two(val x: Int, val y: Int) {\n  operator fun component1() = x\n  \
                  operator fun component2() = y\n}\nfun g(t: Two): Int {\n  val (a, b) = t\n  return a + b\n}\n";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("src/p/G.kt", kt, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        for (declared, used) in [
            (at(kt, "a,", 0), at(kt, "a +", 0)),
            (at(kt, "b)", 0), at(kt, "b\n", 0)),
        ] {
            let symbol = symbol_at(db.db(), file, declared);
            assert!(
                matches!(symbol, Some(DefKind::Local { .. })),
                "{declared:?}"
            );
            assert!(symbol == symbol_at(db.db(), file, used), "{used:?}");
        }
    }

    fn focus_start(targets: &[Destination]) -> TextSize {
        match &targets[0] {
            Destination::Workspace(t) => t.focus_range.start(),
            Destination::Library(l) => panic!("a library target: {l:?}"),
        }
    }

    /// BUG-0921: a declaration's whole range starts at its first token, not
    /// at the blank lines and comments' trivia before it (REQ-9928).
    #[test]
    fn a_target_range_starts_at_the_declaration() {
        let text = "class A {\n\n\n  void run() {}\n  void f() { run(); }\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "run", 1));
        let Destination::Workspace(target) = &targets[0] else {
            panic!("a library target");
        };
        assert_eq!(&text[target.full_range], "void run() {}");
    }

    #[test]
    fn a_local_goes_to_its_declaration() {
        let text = "class A { int f() { int count = 1; return count + 1; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "count", 1));
        assert_eq!(targets.len(), 1, "{targets:?}");
        assert_eq!(focus_start(&targets), at(text, "count", 0));
    }

    #[test]
    fn a_call_goes_to_the_method_and_an_argument_does_not() {
        let text = "class A { int g(int v) { return v; } int f() { int x = 2; return g(x); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let to_g = definition(db.db(), file, at(text, "g(", 1));
        assert_eq!(target_text(text, &to_g), ["g"]);
        assert_eq!(focus_start(&to_g), at(text, "g(", 0));
        let to_x = definition(db.db(), file, at(text, "x)", 0));
        assert_eq!(focus_start(&to_x), at(text, "x =", 0));
    }

    #[test]
    fn a_type_in_a_header_goes_to_its_class() {
        let text = "class B {}\nclass A { B field; B make() { return null; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "B field", 0));
        assert_eq!(target_text(text, &targets), ["B"]);
        assert_eq!(focus_start(&targets), at(text, "B {}", 0));
    }

    /// BUG-0906: a request over every declaration of a file, such as code
    /// lenses, finds the file's declarations once, not once per
    /// declaration.
    #[test]
    fn declaration_lookups_walk_the_file_once() {
        let methods: String = (0..50)
            .map(|i| format!("  int m{i}() {{ return m{}(); }}\n", i.max(1) - 1))
            .collect();
        let text = format!("class A {{\n{methods}}}");
        let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
        let mut db = TestDb::with_logs(logs.clone());
        db.db_mut()
            .set_availability(vlie_salsa::AvailabilityLevel::FullSemantic);
        let file = db.add_java(&text).0;
        db.seal_workspace();
        *logs.lock() = Some(Vec::new());
        let lenses = crate::lenses::code_lenses(db.db(), file);
        assert!(lenses.len() >= 50, "{}", lenses.len());
        let ran = logs.lock().take().unwrap();
        let walks = ran
            .iter()
            .filter(|event| event.contains("declaration_spans"))
            .count();
        assert_eq!(walks, 1, "{ran:?}");
    }

    /// BUG-0836: a field initializer, an initializer block and the members
    /// of an anonymous class are bodies like a method's, so a name in them
    /// resolves and counts as a reference.
    #[test]
    fn names_in_initializers_and_anonymous_classes_resolve() {
        let text = "class A {\n  static int base() { return 1; }\n  int count = base();\n  \
                    { count = base(); }\n  Runnable r = new Runnable() { public void run() { base(); } };\n}";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for n in 1..4 {
            let targets = definition(db.db(), file, at(text, "base", n));
            assert_eq!(focus_start(&targets), at(text, "base", 0), "use {n}");
        }
        let symbol = symbol_at(db.db(), file, at(text, "base", 0)).unwrap();
        let uses: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        assert_eq!(
            uses,
            (1..4).map(|n| at(text, "base", n)).collect::<Vec<_>>()
        );
    }

    /// A Kotlin parameter's default value and a property's accessor are
    /// bodies too, a secondary constructor's and a nested class's included.
    #[test]
    fn names_in_kotlin_default_values_and_accessors_resolve() {
        let text = "fun base() = 1\nfun f(p: Int = base()) = p\nval top: Int get() = base()\n\
                    class C(a: Int = base()) {\n  constructor(b: Int, c: Int = base()) : this(b)\n  \
                    class N { var x: Int\n    get() = base()\n    set(v) { base() } }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for n in 1..=6 {
            let targets = definition(db.db(), file, at(text, "base", n));
            assert_eq!(focus_start(&targets), at(text, "base", 0), "use {n}");
        }
        let symbol = symbol_at(db.db(), file, at(text, "base", 0)).unwrap();
        let uses: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        assert_eq!(
            uses,
            (1..=6).map(|n| at(text, "base", n)).collect::<Vec<_>>()
        );
    }

    /// A Kotlin operator is a use of the function it calls, so go to
    /// definition on an operand still reads the operand alone.
    #[test]
    fn a_kotlin_operator_leaves_its_operands_their_own_definitions() {
        let text = "class V { operator fun plus(o: V) = o }\nfun f(x: V, y: V) = x + y\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        for name in ["x", "y"] {
            let declared = at(text, &format!("{name}: V"), 0);
            let used = at(text, "x + y", 0) + TextSize::from(if name == "x" { 0 } else { 4 });
            assert_eq!(focus_start(&definition(db.db(), file, used)), declared);
        }
    }

    /// Definition, hover and find references on the `use_nth` occurrence of
    /// `name` all reach the declaration at its first occurrence.
    fn assert_name_resolves(
        db: &mut TestDb,
        file: SourceFile,
        text: &str,
        name: &str,
        hover_text: &str,
        uses: &[usize],
    ) {
        db.seal_workspace();
        let declared = at(text, name, 0);
        for &n in uses {
            let offset = at(text, name, n);
            let targets = definition(db.db(), file, offset);
            assert!(!targets.is_empty(), "no definition of `{name}` use {n}");
            assert_eq!(focus_start(&targets), declared, "definition of use {n}");
            let hover = crate::hover::hover(db.db(), file, offset)
                .unwrap_or_else(|| panic!("no hover for use {n}"));
            assert!(
                hover.markdown.contains(hover_text),
                "hover of use {n}: {hover:?}"
            );
        }
        let symbol = symbol_at(db.db(), file, declared).unwrap();
        let found: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        for &n in uses {
            assert!(
                found.contains(&at(text, name, n)),
                "reference {n} of `{name}` in {found:?}"
            );
        }
    }

    /// REQ-8606: a field used in an instance initializer block, a static
    /// initializer and a lambda in a field initializer resolves.
    #[test]
    fn java_fields_resolve_inside_initializers() {
        let cases = [
            ("class A { int count; { count = 1; } }", "count"),
            (
                "class A { static int count; static { count = 1; } }",
                "count",
            ),
            (
                "class A { int count; Runnable r = () -> { count = 2; }; }",
                "count",
            ),
        ];
        for (text, name) in cases {
            let mut db = TestDb::new();
            let file = db.add_java(text).0;
            assert_name_resolves(&mut db, file, text, name, "count", &[1]);
        }
    }

    /// REQ-8606: a constructor parameter used in a Kotlin property
    /// initializer and a property used in an `init` block resolve, and so
    /// does a top-level property used in another's initializer.
    #[test]
    fn kotlin_names_resolve_inside_initializers() {
        let class = "class A(seed: Int) {\n    var count = seed\n    init { count = seed + 1 }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(class).0;
        assert_name_resolves(&mut db, file, class, "seed", "val seed: Int", &[1, 2]);
        let mut db = TestDb::new();
        let file = db.add_kotlin(class).0;
        assert_name_resolves(&mut db, file, class, "count", "count", &[1]);
        let header = "class B(var total: Int) { init { total = 1 } }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(header).0;
        assert_name_resolves(&mut db, file, header, "total", "total", &[1]);
        let top = "val base = 1\nval next = base + 1";
        let mut db = TestDb::new();
        let file = db.add_kotlin(top).0;
        assert_name_resolves(&mut db, file, top, "base", "base", &[1]);
        let sibling = "class P { val first = 1; val second = first + 1 }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(sibling).0;
        assert_name_resolves(&mut db, file, sibling, "first", "first", &[1]);
    }

    /// REQ-8606: a property used in an `init` block is the property, not a
    /// member extension property of the same name.
    #[test]
    fn a_property_in_an_init_block_is_not_a_same_named_extension() {
        let text = "class Ext {\n    val String.count: Int get() = 1\n    var count = 0\n    \
                    init { count = 2 }\n}";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let declared = at(text, "count", 1);
        let targets = definition(db.db(), file, at(text, "count", 2));
        assert_eq!(focus_start(&targets), declared);
        let symbol = symbol_at(db.db(), file, declared).unwrap();
        let found: Vec<TextSize> = crate::references::find_references(db.db(), &symbol, false)
            .iter()
            .map(|r| r.range.start())
            .collect();
        assert_eq!(found, [at(text, "count", 2)]);
    }

    /// JLS 8.10.3: a record's header declares the record's name and, by
    /// each component, a field and an accessor.
    #[test]
    fn a_record_and_its_implied_members_go_to_the_header() {
        let text = "record Pt(int x, int y) { int sum() { return x + y(); } }\n\
                    class U { Pt make() { return new Pt(1, 2); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let to_record = definition(db.db(), file, at(text, "Pt", 2));
        assert_eq!(focus_start(&to_record), at(text, "Pt", 0));
        let to_field = definition(db.db(), file, at(text, "x +", 0));
        assert_eq!(focus_start(&to_field), at(text, "x", 0));
        let to_accessor = definition(db.db(), file, at(text, "y()", 0));
        assert_eq!(target_text(text, &to_accessor), ["y"]);
        assert_eq!(focus_start(&to_accessor), at(text, "y", 0));
    }

    /// REQ-8606: an import's member, `import static p.Util.pad;`, goes to
    /// the member.
    #[test]
    fn a_static_import_goes_to_its_member() {
        let util = "package p;\npublic class Util { public static int pad(int n) { return n; } }";
        let user = "package q;\nimport static p.Util.pad;\nclass U { int f() { return pad(1); } }";
        let mut db = TestDb::new();
        let util_id = db
            .add_file_at("p/Util.java", util, vlie_salsa::Language::Java)
            .1;
        let user_file = db
            .add_file_at("q/U.java", user, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        let targets = definition(db.db(), user_file, at(user, "pad", 0));
        match &targets[..] {
            [Destination::Workspace(t)] => {
                assert_eq!(
                    (t.file, t.focus_range.start()),
                    (util_id, at(util, "pad", 0))
                );
            }
            other => panic!("{other:?}"),
        }
    }

    /// The offset in the last name of the first `needle` in `text`.
    fn end_of(text: &str, needle: &str) -> TextSize {
        TextSize::try_from(text.find(needle).unwrap() + needle.len()).unwrap()
    }

    /// REQ-8606: a Kotlin import of a top-level function, extension or
    /// property goes to its declaration, in source and in a library. A private
    /// function is no import's target.
    #[test]
    fn a_kotlin_import_goes_to_its_top_level_declaration() {
        let util = "package p\nfun pad(n: Int) = n\nval String.dotted get() = 1\n\
                    val width = 2\nprivate fun hidden() {}\n";
        let user = "package q\nimport p.pad\nimport p.dotted\nimport p.width as w\n\
                    import p.hidden\nimport lib.calls.shout\n\
                    import lib.calls.version\nimport other.pad\n";
        let mut db = TestDb::new();
        let util_id = db.add_kotlin(util).1;
        let user_file = db.add_kotlin(user).0;
        db.seal_workspace();
        crate::callables::tests::use_fixture_archives(&mut db);
        for (import, declaration) in [
            ("import p.pad", "fun pad"),
            ("import p.dotted", "val String.dotted"),
            ("import p.width", "val width"),
        ] {
            let targets = definition(db.db(), user_file, end_of(user, import));
            let [Destination::Workspace(target)] = &targets[..] else {
                panic!("{import}: {targets:?}");
            };
            let found = (target.file, target.focus_range.end());
            assert_eq!(found, (util_id, end_of(util, declaration)), "{import}");
        }
        for (import, name) in [
            ("import lib.calls.shout", "shout"),
            ("import lib.calls.version", "version"),
        ] {
            let targets = definition(db.db(), user_file, end_of(user, import));
            let [Destination::Library(target)] = &targets[..] else {
                panic!("{import}: {targets:?}");
            };
            assert_eq!(&target.document.text[target.focus_range], name, "{import}");
            // The declaration in the document is the symbol the import names.
            let (there, _) = crate::library::library_symbol_at(
                db.db(),
                &target.document,
                target.focus_range.start(),
            )
            .expect("a symbol at the declaration");
            let here = symbol_at(db.db(), user_file, end_of(user, import));
            assert!(Some(there) == here, "{import}");
        }
        for import in ["import p.hidden", "import other.pad"] {
            let targets = definition(db.db(), user_file, end_of(user, import));
            assert!(targets.is_empty(), "{import}: {targets:?}");
        }
    }

    /// The declarations the name `import` imports goes to, each as its first
    /// line in its document, over the files `declaring` and the fixture
    /// archives.
    fn imported(declaring: &[(&str, Language)], import: &str, language: Language) -> Vec<String> {
        let mut db = TestDb::new();
        for (text, language) in declaring {
            db.add_file_lang(text, *language);
        }
        let end = if language == Language::Java { ";" } else { "" };
        let user = format!("package q{end}\n{import}{end}\n");
        let file = db.add_file_lang(&user, language).0;
        db.seal_workspace();
        let fixtures = concat!(env!("CARGO_MANIFEST_DIR"), "/../vlie-stubs/tests/fixtures/");
        let archives = [
            "stdlib-slice.jar",
            "kotlin-callables.jar",
            "kotlin-renamed-facade.jar",
        ];
        crate::callables::tests::use_archives(
            &mut db,
            archives.map(|jar| std::path::Path::new(fixtures).join(jar)),
        );
        let line = |text: &str, range: TextRange| {
            let line = text[range].lines().next().unwrap_or_default();
            line.to_owned()
        };
        let name = import.split(" as ").next().unwrap_or(import);
        definition(db.db(), file, end_of(&user, name))
            .iter()
            .map(|target| match target {
                Destination::Workspace(target) => {
                    let source = db.db().lookup_file(target.file).unwrap();
                    line(source.content(db.db()), target.full_range)
                }
                Destination::Library(target) => line(&target.document.text, target.full_range),
            })
            .collect()
    }

    /// REQ-8606: an import goes to everything it imports: the class of the
    /// name and each overload of a function, in every file and archive, a
    /// property among them, and each overload of an object's or a Java class's
    /// member.
    #[test]
    fn an_import_goes_to_every_declaration_of_its_name() {
        let first = "package lib.calls\nclass launch\nfun launch(a: String) {}\n";
        let second = "package lib.calls\nfun launch(b: Long) {}\nval launch = 1\n\
                      private fun launch(hidden: Int) {}\n";
        let kotlin = Language::Kotlin;
        assert_eq!(
            imported(
                &[(first, kotlin), (second, kotlin)],
                "import lib.calls.launch",
                kotlin
            ),
            [
                "class launch",
                "fun launch(a: String) {}",
                "fun launch(b: Long) {}",
                "val launch = 1",
                "fun launch(count: Int): Int",
            ]
        );
        assert_eq!(
            imported(&[], "import lib.tools.pick as choose", kotlin).len(),
            5
        );
        let object = "package p\nobject Tools { fun go(a: Int) {}\nfun go(b: String) {} }\n";
        assert_eq!(
            imported(&[(object, kotlin)], "import p.Tools.go", kotlin),
            ["fun go(a: Int) {}", "fun go(b: String) {}"]
        );
        let java =
            "package p; class Util {\nstatic void go(int a) {}\nstatic void go(long b) {}\n}";
        assert_eq!(
            imported(
                &[(java, Language::Java)],
                "import static p.Util.go",
                Language::Java
            ),
            ["static void go(int a) {}", "static void go(long b) {}"]
        );
    }

    /// REQ-8606: an import of a typealias goes to the alias, in source and in
    /// a library, and not to the class it names.
    #[test]
    fn an_import_of_a_typealias_goes_to_the_alias() {
        let kotlin = Language::Kotlin;
        let alias = "package p\nclass Row\ntypealias Rows = Row\nfun Rows() = Row()\n";
        assert_eq!(
            imported(&[(alias, kotlin)], "import p.Rows", kotlin),
            ["fun Rows() = Row()", "typealias Rows = Row"]
        );
        assert_eq!(
            imported(&[], "import lib.calls.Names", kotlin),
            ["typealias Names = List<String>"]
        );
        assert_eq!(
            imported(&[], "import lib.calls.HiddenNames", kotlin),
            [""; 0]
        );
    }

    /// REQ-8606: a for-each variable has no syntax pointer, only the range
    /// of its name, and its uses still go there.
    #[test]
    fn a_for_each_variable_goes_to_its_declaration() {
        let text = "class A { int f(int[] xs) { int s = 0; for (int each : xs) { s += each; } return s; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "each", 1));
        assert_eq!(focus_start(&targets), at(text, "each", 0));
    }

    /// REQ-8606: a class's type parameter is a type, so its uses go to its
    /// declaration. A method's own one of the same name hides it, and has
    /// no symbol yet, because `DefKind::TypeParam` names only a class's.
    #[test]
    fn a_class_type_parameter_goes_to_its_declaration() {
        let text = "class A<T> { T get(T v) { T x = v; return x; } <T> T id(T u) { return u; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for n in 1..4 {
            let targets = definition(db.db(), file, at(text, "T", n));
            assert_eq!(focus_start(&targets), at(text, "T", 0), "T use {n}");
        }
        assert!(definition(db.db(), file, at(text, "T u", 0)).is_empty());
    }

    #[test]
    fn a_generic_method_is_named_after_its_type_parameters() {
        let text = "class A { <T> T pick(T a) { return a; } int f() { pick(1); return 0; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "pick", 1));
        assert_eq!(target_text(text, &targets), ["pick"]);
        assert_eq!(focus_start(&targets), at(text, "pick", 0));
    }

    /// REQ-1332: a class literal names its class, the last segment of a
    /// qualified one included, and an array's class literal its element
    /// class.
    #[test]
    fn a_class_literal_goes_to_its_class() {
        let text = "class Foo { static class Bar {} }\n\
                    class A { Object f() { Object a = Foo.class; Object b = Foo.Bar.class; return Foo[].class; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(text, "Foo.class", 0), at(text, "Foo", 0)),
            (at(text, "Bar.class", 0), at(text, "Bar", 0)),
            (at(text, "Foo[]", 0), at(text, "Foo", 0)),
        ] {
            let targets = definition(db.db(), file, use_at);
            assert_eq!(targets.len(), 1, "{use_at:?}: {targets:?}");
            assert_eq!(focus_start(&targets), declared_at, "{use_at:?}");
        }
    }

    /// REQ-1332: each type segment of a qualified name in an expression
    /// names its type, `Inner` in `Outer.Inner.CONST` included, whether the
    /// qualifier is a type or a package.
    #[test]
    fn each_type_segment_of_a_qualified_name_goes_to_its_type() {
        let outer = "package p;\npublic class Outer { public static class Inner { public static final int CONST = 1; } }";
        let user = "package q;\nimport p.Outer;\nclass U {\n  int f() { return Outer.Inner.CONST; }\n  \
                    int g() { return p.Outer.Inner.CONST; }\n}";
        let mut db = TestDb::new();
        let outer_id = db
            .add_file_at("p/Outer.java", outer, vlie_salsa::Language::Java)
            .1;
        let user_file = db
            .add_file_at("q/U.java", user, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(user, "Outer.Inner", 0), at(outer, "Outer", 0)),
            (at(user, "Inner.CONST", 0), at(outer, "Inner", 0)),
            (at(user, "CONST", 0), at(outer, "CONST", 0)),
            (at(user, "Outer.Inner", 1), at(outer, "Outer", 0)),
            (at(user, "Inner.CONST", 1), at(outer, "Inner", 0)),
        ] {
            match &definition(db.db(), user_file, use_at)[..] {
                [Destination::Workspace(t)] => {
                    assert_eq!((t.file, t.focus_range.start()), (outer_id, declared_at));
                }
                other => panic!("{use_at:?}: {other:?}"),
            }
        }
    }

    /// REQ-1332: a JDK type named by a class literal or as the qualifier of
    /// a nested type has a definition. Skipped on a machine without a JDK.
    #[test]
    fn jdk_types_named_in_an_expression_have_a_definition() {
        let text = "import java.util.Map;\n\
                    class A { Object f() { Object m = Map.class; return Thread.State.NEW; } }";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        for (use_at, fqn) in [
            (at(text, "Map.class", 0), "java.util.Map"),
            (at(text, "State", 0), "java.lang.Thread.State"),
        ] {
            match symbol_at(db.db(), file, use_at) {
                Some(DefKind::Type(tid)) => assert_eq!(tid.fqn(db.db()).display(), fqn),
                _ => panic!("{fqn} has no type symbol"),
            }
        }
    }

    /// A database holding the Java file `text` with the release 17 JDK on
    /// its classpath, or `None` on a machine without a JDK.
    fn with_jdk(text: &str) -> Option<(TestDb, SourceFile)> {
        let image = vlie_stubs::detect_jdk().path()?.to_path_buf();
        let ct_sym = vlie_stubs::jdk_release_view(&image, 17)?;
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        let entry = vlie_salsa::JarEntry::at_release(ct_sym, [7u8; 16], 17);
        let jars: Arc<[vlie_salsa::JarEntry]> = Arc::from(vec![entry]);
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        db.seal_workspace();
        Some((db, file))
    }

    /// REQ-1332: an annotation's name goes to the annotation type, each
    /// segment of a qualified one to its type, a class literal among its
    /// arguments to its class, and an element's name to the element.
    #[test]
    fn annotation_names_go_to_their_declarations() {
        let ann = "package p;\npublic @interface Ann {\n  int value() default 0;\n  \
                   Class<?> using() default Object.class;\n  \
                   @interface Inner { int value(); }\n}";
        let user = "package q;\nimport p.Ann;\nclass Codec {}\n\
                    @Ann(using = Codec.class)\nclass U {\n  \
                    @p.Ann.Inner(value = 2) int field;\n  @Ann(3) void f() {}\n}";
        let mut db = TestDb::new();
        let ann_id = db
            .add_file_at("p/Ann.java", ann, vlie_salsa::Language::Java)
            .1;
        let user_file = db
            .add_file_at("q/U.java", user, vlie_salsa::Language::Java)
            .0;
        let user_id = user_file.file_id(db.db());
        db.seal_workspace();
        for (use_at, declared) in [
            (at(user, "Ann(using", 0), (ann_id, at(ann, "Ann", 0))),
            (at(user, "using", 0), (ann_id, at(ann, "using", 0))),
            (at(user, "Codec.class", 0), (user_id, at(user, "Codec", 0))),
            (at(user, "Ann.Inner", 0), (ann_id, at(ann, "Ann", 0))),
            (at(user, "Inner", 0), (ann_id, at(ann, "Inner", 0))),
            (at(user, "value", 0), (ann_id, at(ann, "value", 1))),
            (at(user, "Ann(3)", 0), (ann_id, at(ann, "Ann", 0))),
        ] {
            match &definition(db.db(), user_file, use_at)[..] {
                [Destination::Workspace(t)] => {
                    assert_eq!((t.file, t.focus_range.start()), declared, "{use_at:?}");
                }
                other => panic!("{use_at:?}: {other:?}"),
            }
        }
    }

    /// REQ-1332: a Kotlin annotation's name goes to its type, through a
    /// package, an import alias, a use-site target and a group too.
    #[test]
    fn kotlin_annotation_names_go_to_their_types() {
        let ann = "package p\nannotation class Ann(val n: Int = 0) { annotation class Inner }";
        let user = "@file:p.Ann\npackage q\nimport p.Ann\nimport p.Ann as Other\n\
                    @Ann(1) class U(@param:Ann val a: Int) {\n  @p.Ann.Inner fun f() {}\n  \
                    @[Ann Other(2)] val b = 1\n}\n@Ann fun g() {}";
        let mut db = TestDb::new();
        let kotlin = vlie_salsa::Language::Kotlin;
        let ann_id = db.add_file_at("p/Ann.kt", ann, kotlin).1;
        let user_file = db.add_file_at("q/U.kt", user, kotlin).0;
        db.seal_workspace();
        let outer = at(ann, "Ann", 0);
        for (use_at, declared) in [
            (at(user, "Ann\npackage", 0), outer),
            (at(user, "Ann(1)", 0), outer),
            (at(user, "Ann val", 0), outer),
            (at(user, "Ann.Inner", 0), outer),
            (at(user, "Inner", 0), at(ann, "Inner", 0)),
            (at(user, "Ann Other", 0), outer),
            (at(user, "Other(2)", 0), outer),
            (at(user, "Ann fun", 0), outer),
        ] {
            match &definition(db.db(), user_file, use_at)[..] {
                [Destination::Workspace(t)] => {
                    assert_eq!(
                        (t.file, t.focus_range.start()),
                        (ann_id, declared),
                        "{use_at:?}"
                    );
                }
                other => panic!("{use_at:?}: {other:?}"),
            }
        }
    }

    /// REQ-1332, REQ-6891: a name in an annotation's value has a definition,
    /// wherever the annotation is: on a member, a parameter or a local, in a
    /// local class and on an expression.
    #[test]
    fn names_in_annotation_values_have_a_definition() {
        let java = "@interface A { int value(); }\nclass C {\n  static final int N = 1;\n  \
                    @A(N) void f() {\n    final int m = 2;\n    @A(m) int a = 0;\n    \
                    class L { @A(N) int g; @A(m) void h(@A(N) int p) {} }\n  }\n}";
        let kotlin = "annotation class A(val v: Int)\nconst val N = 1\n\
                      @A(N) class C<@A(N) T>(@A(N) val p: Int) {\n  \
                      @A(N) val q: Int\n    @A(N) get() = 1\n  \
                      @A(v = N) fun f(@A(N) x: Int) {\n    @A(N) val l = 1\n    \
                      class L { @A(N) fun h() {}\n @A(N) val i = 1 }\n    @A(N) l\n  }\n}\n\
                      @A(N) typealias T = Int\n";
        for (text, (db, file), name) in [
            (java, TestDb::single_java(java), "N"),
            (java, TestDb::single_java(java), "m"),
            (kotlin, TestDb::single_kotlin(kotlin), "N"),
        ] {
            let declared = at(text, &format!("{name} = "), 0);
            let close = format!("{name})");
            let uses: Vec<TextSize> = text
                .match_indices(&close)
                .map(|(i, _)| TextSize::from(i as u32))
                .collect();
            assert!(uses.len() >= 2);
            for use_at in uses {
                match &definition(db.db(), file, use_at)[..] {
                    [Destination::Workspace(t)] => {
                        assert_eq!(t.focus_range.start(), declared, "{name} at {use_at:?}");
                    }
                    other => panic!("{name} at {use_at:?}: {other:?}"),
                }
            }
        }
    }

    /// REQ-1332: a JDK annotation and its element names have a definition.
    /// Skipped on a machine without a JDK.
    #[test]
    fn jdk_annotation_names_have_a_definition() {
        let text = "class A {\n  @Override public String toString() { return \"\"; }\n  \
                    @SuppressWarnings(value = \"x\") void f() {}\n}";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        for (use_at, fqn) in [
            (at(text, "Override", 0), "java.lang.Override"),
            (
                at(text, "SuppressWarnings", 0),
                "java.lang.SuppressWarnings",
            ),
        ] {
            match symbol_at(db.db(), file, use_at) {
                Some(DefKind::Type(tid)) => assert_eq!(tid.fqn(db.db()).display(), fqn),
                _ => panic!("{fqn} has no type symbol"),
            }
        }
        match symbol_at(db.db(), file, at(text, "value", 0)) {
            Some(DefKind::Function(member)) => {
                assert_eq!(
                    member.owner.fqn(db.db()).display(),
                    "java.lang.SuppressWarnings"
                );
                assert_eq!(
                    def_name(db.db(), view_of(db.db(), file), &DefKind::Function(member))
                        .as_deref(),
                    Some("value")
                );
            }
            _ => panic!("the element `value` has no method symbol"),
        }
    }

    /// A file whose annotations give element values that name a class
    /// literal, a qualified constant and enum constants, on a class, a
    /// field, a method, a parameter and an element's default.
    pub(crate) const ELEMENT_VALUES: &str = "package q;\n\
        @interface A { Class<?> x() default Object.class; int y() default 0; E z() default E.V; }\n\
        enum E { V, W }\n\
        class Outer { static class Inner { static final int K = 1; } }\n\
        class C {}\n\
        @A(z = E.W)\n\
        class U {\n  @A(x = C.class) int f;\n  \
        @A(y = Outer.Inner.K) void m(@A(y = Outer.Inner.K) int p) {}\n}";

    /// REQ-1334, ADR-0766: every name in an annotation's element values
    /// goes to its declaration, as the same name in a method body does.
    #[test]
    fn names_in_element_values_go_to_their_declarations() {
        let text = ELEMENT_VALUES;
        let mut db = TestDb::new();
        let file = db
            .add_file_at("q/U.java", text, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(text, "C.class", 0), at(text, "C {}", 0)),
            (at(text, "Outer.Inner", 0), at(text, "Outer {", 0)),
            (at(text, "Inner.K", 0), at(text, "Inner {", 0)),
            (at(text, "K)", 0), at(text, "K = 1", 0)),
            (at(text, "Outer.Inner", 1), at(text, "Outer {", 0)),
            (at(text, "Inner.K", 1), at(text, "Inner {", 0)),
            (at(text, "K)", 1), at(text, "K = 1", 0)),
            (at(text, "E.W", 0), at(text, "E { V", 0)),
            (at(text, "W)", 0), at(text, "W }", 0)),
            (at(text, "E.V", 0), at(text, "E { V", 0)),
            (at(text, "V; }", 0), at(text, "V, W", 0)),
        ] {
            let targets = definition(db.db(), file, use_at);
            assert_eq!(targets.len(), 1, "{use_at:?}: {targets:?}");
            assert_eq!(focus_start(&targets), declared_at, "{use_at:?}");
        }
    }

    /// ADR-0766: a type's own annotations resolve in the scope around the
    /// type and its members' in the type, as javac reads them: `In`'s
    /// annotation gives `S.K`, 2, and its field's `In.K`, 3.
    #[test]
    fn element_values_resolve_in_their_declarations_scope() {
        let text = "@interface A { int y() default 0; }\n\
                    class S { static final int K = 2;\n  \
                    @A(y = K) static class In { static final int K = 3; @A(y = K) int f; } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        for (use_at, declared_at) in [
            (at(text, "K)", 0), at(text, "K = 2", 0)),
            (at(text, "K)", 1), at(text, "K = 3", 0)),
        ] {
            let targets = definition(db.db(), file, use_at);
            assert_eq!(targets.len(), 1, "{use_at:?}: {targets:?}");
            assert_eq!(focus_start(&targets), declared_at, "{use_at:?}");
        }
    }

    /// REQ-1334: a library type and constant named in an element value
    /// resolve and are references of the file. Skipped on a machine
    /// without a JDK.
    #[test]
    fn library_names_in_element_values_resolve() {
        let text = "import java.util.Map;\n\
                    @interface L { Thread.State s(); Class<?> c(); }\n\
                    class A { @L(s = Thread.State.NEW, c = Map.class) int f; }";
        let Some((db, file)) = with_jdk(text) else {
            return;
        };
        let references = crate::references::file_references(db.db(), file);
        for (use_at, fqn) in [
            (at(text, "Thread.State.NEW", 0), "java.lang.Thread"),
            (at(text, "State.NEW", 0), "java.lang.Thread.State"),
            (at(text, "Map.class", 0), "java.util.Map"),
        ] {
            let symbol = symbol_at(db.db(), file, use_at);
            match &symbol {
                Some(DefKind::Type(tid)) => assert_eq!(tid.fqn(db.db()).display(), fqn),
                _ => panic!("{fqn} has no type symbol"),
            }
            assert!(
                references
                    .of(symbol.as_ref().unwrap())
                    .iter()
                    .any(|(range, _)| range.start() == use_at),
                "{fqn} is no reference"
            );
        }
        let constant = symbol_at(db.db(), file, at(text, "NEW", 0));
        match &constant {
            Some(kind @ DefKind::Field(_)) => {
                assert_eq!(
                    def_name(db.db(), view_of(db.db(), file), kind).as_deref(),
                    Some("NEW")
                );
            }
            _ => panic!("`NEW` has no field symbol"),
        }
        assert!(
            references
                .of(constant.as_ref().unwrap())
                .iter()
                .any(|(range, _)| range.start() == at(text, "NEW", 0))
        );
    }

    #[test]
    fn a_declaration_name_is_its_own_definition() {
        let text = "class A { void run() {} }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let targets = definition(db.db(), file, at(text, "run", 0));
        assert_eq!(target_text(text, &targets), ["run"]);
    }
}

#[cfg(test)]
mod alias_editor_tests {
    use super::*;

    #[test]
    fn alias_uses_keep_the_expanded_class_editor_requests() {
        let text = "package q\nopen class Row\nclass Sub : Row()\ntypealias Rows = Row\nval r: Rows? = null\n";
        let mut fixture = vlie_salsa::TestDb::new();
        let (file, _) = fixture.add_kotlin(text);
        fixture.seal_workspace();
        let db = fixture.db();
        let offset = TextSize::from(text.rfind("Rows").unwrap() as u32);
        let tid = crate::hierarchy::type_at(db, file, offset).unwrap();
        assert_eq!(tid.fqn(db).display(), "q.Row");
        let implementations = crate::implementation::implementation(db, file, offset);
        assert!(implementations.iter().any(|target| &text
            [usize::from(target.focus_range.start())..usize::from(target.focus_range.end())]
            == "Sub"));
        assert_eq!(
            crate::moniker::moniker(db, file, offset)
                .unwrap()
                .identifier,
            "q/Row"
        );
    }
}
