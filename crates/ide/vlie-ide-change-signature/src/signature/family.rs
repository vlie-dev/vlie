// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Connected override family resolution for Java change signature.

use std::sync::Arc;

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{FunctionItem, MemberItem, Modifiers, Visibility};
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::navigation::{
    declaration_node, declaration_node_at, def_location, header_name, symbol_view, type_decl,
};
use crate::refactor::change_signature::Refusal;
use crate::references::OverrideFamily;

/// One workspace declaration in the override family of a Java method or
/// constructor.
#[derive(Clone, PartialEq, Eq)]
pub struct FamilyMember<'db> {
    /// The method or constructor symbol.
    pub symbol: DefKind<'db>,
    /// The declaring type.
    pub owner: TypeId<'db>,
    /// The member ID inside `owner`.
    pub member: MemberId<'db>,
    /// The workspace source file declaring this member.
    pub file: SourceFile,
    /// The class view of `file`.
    pub view: ClassViewKey<'db>,
    /// Whether this member is a constructor.
    pub is_constructor: bool,
    /// Whether the declaring type is an interface or annotation interface.
    pub is_interface_member: bool,
    /// Whether this member has no body (`abstract` or interface method without
    /// `default`/`static`/`private` body).
    pub is_abstract: bool,
    /// Whether no other member of the family belongs to a supertype of `owner`.
    pub is_root: bool,
}

impl std::fmt::Debug for FamilyMember<'_> {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("FamilyMember")
            .field("is_constructor", &self.is_constructor)
            .field("is_interface_member", &self.is_interface_member)
            .field("is_abstract", &self.is_abstract)
            .field("is_root", &self.is_root)
            .finish()
    }
}

impl<'db> FamilyMember<'db> {
    /// Whether this declaration lives in a Kotlin file.
    pub(super) fn is_kotlin(&self, db: &dyn Db) -> bool {
        self.file.language(db).is_kotlin()
    }

    /// Resolves this member's full-CST declaration node (`METHOD_DECL`,
    /// `CONSTRUCTOR_DECL`, or `KT_FUN_DECL`), including members of anonymous
    /// and local classes.
    pub(super) fn cst_node(&self, db: &dyn Db) -> Option<SyntaxNode> {
        let root = vlie_parse_queries::queries::full_cst(db, self.file).cst();
        if let Some(location) = def_location(db, &self.symbol)
            && let Some(stub_node) = declaration_node(db, location.file, location.ast_id)
        {
            return declaration_node_at(&root, (stub_node.text_range(), stub_node.kind()));
        }
        let target = crate::navigation::def_target(db, &self.symbol)?;
        let kind = if self.is_constructor {
            SyntaxKind::CONSTRUCTOR_DECL
        } else if self.is_kotlin(db) {
            SyntaxKind::KT_FUN_DECL
        } else {
            SyntaxKind::METHOD_DECL
        };
        declaration_node_at(&root, (target.full_range, kind))
    }
}

/// Resolves the connected override family of `symbol` (a workspace Java method
/// or constructor) and verifies that every member lives in editable workspace
/// sources.
///
/// For a constructor or a `private`/`static` method, the family holds only
/// `symbol`. For an overridable method, the family includes every overridden
/// method above, every workspace overrider below (including anonymous and local
/// classes), sibling overrides, and interface methods implemented through
/// workspace subtypes.
///
/// # Errors
/// Returns [`Refusal::LibraryMember`] when any overridden or overriding member
/// is outside workspace sources, [`Refusal::UnknownSupertype`] when a
/// supertype of an overridable member does not resolve,
/// [`Refusal::InvalidOption`] when an unresolved parameter type leaves open
/// whether a method belongs to the family, or another [`Refusal`]
/// when a member is generated, native, an entry point, or has a syntax error.
pub fn override_family<'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Result<Vec<FamilyMember<'db>>, Refusal> {
    match symbol {
        DefKind::Constructor(member) => Ok(vec![validate_constructor(db, member)?]),
        DefKind::Function(member) => method_family(db, view, member),
        _ => Err(Refusal::NotACall),
    }
}

fn validate_constructor<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
) -> Result<FamilyMember<'db>, Refusal> {
    let source = source_file_of(db, member.owner)?;
    if source.language(db) != Language::Java {
        return Err(Refusal::NotACall);
    }
    let view = symbol_view(db, source);
    let symbol = DefKind::Constructor(member);
    if vlie_salsa::is_generated(db, source)
        || crate::rename::plugin_declaration(db, source, &symbol)
    {
        return Err(Refusal::Generated);
    }
    let Some(item) = member_constructor_item(db, member) else {
        return Err(Refusal::SyntaxError);
    };
    let entry = FamilyMember {
        symbol,
        owner: member.owner,
        member,
        file: source,
        view,
        is_constructor: true,
        is_interface_member: false,
        is_abstract: false,
        is_root: true,
    };
    let node = entry.cst_node(db).ok_or(Refusal::SyntaxError)?;
    if node.kind() != SyntaxKind::CONSTRUCTOR_DECL {
        return Err(Refusal::SyntaxError);
    }
    check_syntax_errors(db, source, &node)?;
    if !check_param_count(&node, item.params.len()) {
        return Err(Refusal::SyntaxError);
    }
    Ok(entry)
}

fn method_family<'db>(
    db: &'db dyn Db,
    initial_view: ClassViewKey<'db>,
    member: MemberId<'db>,
) -> Result<Vec<FamilyMember<'db>>, Refusal> {
    let root_source = source_file_of(db, member.owner)?;
    let root_view = symbol_view(db, root_source);
    let item = member_function_item(db, member).ok_or(Refusal::SyntaxError)?;
    let class = type_decl(db, root_view, member.owner);
    let non_virtual = item.modifiers.contains(Modifiers::STATIC)
        || item.visibility == Visibility::Private
        || class.is_kotlin_file_facade(db);

    let seed = DefKind::Function(member);
    let connected = if non_virtual {
        OverrideFamily {
            members: vec![seed],
            certain: true,
        }
    } else {
        crate::implementation::connected_family(db, initial_view, seed)
    };
    let raw_symbols = connected.members;

    // Check first whether any member of the override family lives outside
    // workspace sources (library/JDK bytecode) before checking local
    // supertype resolution, so a library override always reports
    // `Refusal::LibraryMember`.
    for sym in &raw_symbols {
        let DefKind::Function(m) = sym else {
            return Err(Refusal::NotACall);
        };
        let _ = source_file_of(db, m.owner)?;
    }
    if !connected.certain {
        return Err(Refusal::InvalidOption(SmolStr::new_static(
            "the method may override another one, or be overridden, \
             as a type of its parameters doesn't resolve",
        )));
    }

    let mut members = Vec::with_capacity(raw_symbols.len());
    for sym in raw_symbols {
        let DefKind::Function(m) = sym else {
            return Err(Refusal::NotACall);
        };
        let entry = validate_method_member(db, m, non_virtual)?;
        members.push(entry);
    }

    // Compute `is_root` for each member: a member is a root when no other
    // member in the family belongs to a strict supertype of its owner.
    let owners: FxHashSet<TypeId<'db>> = members.iter().map(|m| m.owner).collect();
    for entry in &mut members {
        if entry.is_constructor || non_virtual {
            entry.is_root = true;
            continue;
        }
        let sups = crate::implementation::all_supertypes(db, entry.view, entry.owner);
        entry.is_root = !sups
            .iter()
            .any(|sup| *sup != entry.owner && owners.contains(sup));
    }

    // Deterministic order by (file path, declaration start offset).
    members.sort_by(|a, b| {
        let a_path = a.file.path(db);
        let b_path = b.file.path(db);
        let a_pos = a.cst_node(db).map(|n| n.text_range().start());
        let b_pos = b.cst_node(db).map(|n| n.text_range().start());
        a_path.cmp(b_path).then_with(|| a_pos.cmp(&b_pos))
    });

    Ok(members)
}

fn validate_method_member<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    non_virtual: bool,
) -> Result<FamilyMember<'db>, Refusal> {
    let source = source_file_of(db, member.owner)?;
    let view = symbol_view(db, source);
    let symbol = DefKind::Function(member);
    if vlie_salsa::is_generated(db, source)
        || crate::rename::plugin_declaration(db, source, &symbol)
    {
        return Err(Refusal::Generated);
    }
    let item = member_function_item(db, member).ok_or(Refusal::SyntaxError)?;
    if is_entry_point(&item) {
        return Err(Refusal::EntryPoint);
    }
    if item
        .modifiers
        .contains(Modifiers::NATIVE | Modifiers::EXTERNAL)
    {
        return Err(Refusal::Native);
    }
    let class = type_decl(db, view, member.owner);
    if (item.modifiers | class.modifiers(db)).contains(Modifiers::EXPECT | Modifiers::ACTUAL) {
        return Err(Refusal::ExpectActual);
    }
    if item
        .modifiers
        .contains(Modifiers::OPERATOR | Modifiers::INFIX)
    {
        return Err(Refusal::Convention);
    }
    if !item.context_params.is_empty() {
        return Err(Refusal::ContextParameter);
    }
    if item.params.iter().any(|p| p.has_default())
        || item
            .annotations
            .iter()
            .any(|a| a.simple_name_is("JvmOverloads"))
    {
        return Err(Refusal::DefaultValue);
    }
    if !non_virtual && !vlie_inference_bodies::supertypes_resolved(db, view, member.owner) {
        return Err(Refusal::UnknownSupertype);
    }
    let is_interface_member = class.kind(db).is_interface_like();
    let entry = FamilyMember {
        symbol,
        owner: member.owner,
        member,
        file: source,
        view,
        is_constructor: false,
        is_interface_member,
        is_abstract: !item.has_body,
        is_root: false,
    };
    let node = entry.cst_node(db).ok_or(Refusal::SyntaxError)?;
    check_syntax_errors(db, source, &node)?;
    if !check_param_count(&node, item.params.len()) {
        return Err(Refusal::SyntaxError);
    }
    Ok(entry)
}

fn source_file_of(db: &dyn Db, owner: TypeId<'_>) -> Result<SourceFile, Refusal> {
    let file_id = match owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => file,
        DeclOrigin::Bytecode
        | DeclOrigin::MethodTypeParams { .. }
        | DeclOrigin::BytecodeMethodTypeParams { .. }
        | DeclOrigin::InnerMethodTypeParams { .. }
        | DeclOrigin::TypeAliasTypeParams { .. }
        | DeclOrigin::LocalFunctionTypeParams { .. }
        | DeclOrigin::Schema { .. }
        | DeclOrigin::Error => return Err(Refusal::LibraryMember),
    };
    db.lookup_file(file_id).ok_or(Refusal::LibraryMember)
}

fn check_syntax_errors(db: &dyn Db, file: SourceFile, node: &SyntaxNode) -> Result<(), Refusal> {
    let errors = &vlie_parse_queries::queries::full_cst(db, file).errors;
    if errors
        .iter()
        .any(|error| error.range.intersect(node.text_range()).is_some())
    {
        return Err(Refusal::SyntaxError);
    }
    Ok(())
}

fn check_param_count(node: &SyntaxNode, expected: usize) -> bool {
    let Some(list) = node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::PARAM_LIST | SyntaxKind::KT_PARAM_LIST))
    else {
        return false;
    };
    let actual = list
        .children()
        .filter(|p| {
            matches!(p.kind(), SyntaxKind::PARAM | SyntaxKind::KT_PARAM)
                && !vlie_item_tree::decl_syntax::is_receiver_parameter(p)
        })
        .count();
    actual == expected
}

fn is_entry_point(item: &FunctionItem) -> bool {
    match item.name.as_str() {
        "main" => true,
        "readObject" | "writeObject" => {
            item.visibility == Visibility::Private && item.params.len() == 1
        }
        _ => false,
    }
}

/// Reads the [`FunctionItem`] of a source, local, or anonymous class method.
pub(super) fn member_function_item(db: &dyn Db, member: MemberId<'_>) -> Option<FunctionItem> {
    if let Some(MemberItem::Method(f)) = crate::navigation::body_member_item(db, member) {
        return Some(f);
    }
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    match vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        Some(class) => match class.members.get(index)? {
            MemberItem::Method(function) => Some(function.clone()),
            _ => None,
        },
        None => match tree.items.get(index)? {
            vlie_item_tree::Item::Function(function) => Some(function.clone()),
            _ => None,
        },
    }
}

/// Reads the [`vlie_item_tree::ConstructorItem`] of a source class constructor.
pub(super) fn member_constructor_item(
    db: &dyn Db,
    member: MemberId<'_>,
) -> Option<vlie_item_tree::ConstructorItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let class = vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db))?;
    match class.members.get(member.index as usize)? {
        MemberItem::Constructor(ctor) => Some(ctor.clone()),
        _ => None,
    }
}

/// Extracts parameter nodes (excluding Java receiver parameters) from a
/// declaration CST node.
pub(super) fn value_parameter_nodes(node: &SyntaxNode) -> Option<(SyntaxNode, Vec<SyntaxNode>)> {
    let list = node
        .children()
        .find(|c| matches!(c.kind(), SyntaxKind::PARAM_LIST | SyntaxKind::KT_PARAM_LIST))?;
    let params = list
        .children()
        .filter(|p| {
            matches!(p.kind(), SyntaxKind::PARAM | SyntaxKind::KT_PARAM)
                && !vlie_item_tree::decl_syntax::is_receiver_parameter(p)
        })
        .collect();
    Some((list, params))
}

/// Reads the written name of a parameter node.
pub(super) fn param_node_name(param: &SyntaxNode) -> Option<SmolStr> {
    let tok = header_name(param)?;
    Some(vlie_parse_queries::identifier_name(tok.text()).into())
}

/// The imports that the types in the declaration of `member` are read with,
/// those of `file` for a member of a class file.
pub(super) fn member_imports<'db>(
    db: &'db dyn Db,
    member: MemberId<'db>,
    file: SourceFile,
) -> Arc<FileImportMap<'db>> {
    let declaring = match member.owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => db.lookup_file(file),
        _ => None,
    };
    vlie_name_resolution::file_import_map(db, declaring.unwrap_or(file))
}
