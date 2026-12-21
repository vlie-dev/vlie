// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rename (SPC-0360): a symbol and every reference to it.
//!
//! The edits are find references' results with the declaration, so a
//! method's overrides and the methods it overrides are renamed with it
//! (REQ-8604). Renaming a class renames its constructors too, and the file
//! of a top-level class the file is named after (REQ-8754).

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{FileId, Language};
use vlie_def::{MemberDeclKind, Modifiers};
use vlie_hir::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin, SourceFile};

use crate::navigation::{def_location, def_name, def_target, symbol_at, symbol_view, type_decl};
use crate::references::find_references;
use crate::spelling::{Spellings, UseSite};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Why a rename or a file move is refused before `FullSemantic`: its edit
/// needs every reference, which only the analyzed workspace finds, and a
/// partial edit is never made (REQ-6047).
pub(crate) const UNANALYZED: RenameError = RenameError::NotRenamable {
    reason: "before the workspace is analyzed",
};

/// Why a rename is refused.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum RenameError {
    /// Nothing renamable is at the position.
    NoSymbol,
    /// The symbol can't be renamed here (REQ-1450, REQ-1454).
    NotRenamable {
        /// Why, for the editor to show.
        reason: &'static str,
    },
    /// The new name isn't an identifier of the declaration's language
    /// (REQ-1451).
    InvalidName(SmolStr),
    /// The new name is already declared where the symbol is (REQ-1452).
    Conflict {
        /// The declaration the new name would clash with.
        conflicting_with: SmolStr,
    },
    /// The rename's edit can't be made whole (REQ-9919).
    Edit(TransactionError),
}

impl std::fmt::Display for RenameError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        match self {
            RenameError::NoSymbol => f.write_str("nothing to rename here"),
            RenameError::NotRenamable { reason } => write!(f, "can't rename {reason}"),
            RenameError::InvalidName(name) => write!(f, "`{name}` isn't a valid name"),
            RenameError::Conflict { conflicting_with } => {
                write!(f, "`{conflicting_with}` is already declared here")
            }
            RenameError::Edit(error) => write!(f, "can't rename: {error}"),
        }
    }
}

/// The name at `offset` and its range, when rename accepts the symbol
/// there (REQ-9861).
pub fn prepare_rename(
    db: &dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Result<(TextRange, SmolStr), RenameError> {
    let (symbol, _) = renamable(db, file, offset)?;
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = vlie_parser::SyntaxNode::new_root(parse.green().clone());
    let token = crate::navigation::identifier_at(&root, offset).ok_or(RenameError::NoSymbol)?;
    let name = def_name(db, symbol_view(db, file), &symbol).ok_or(RenameError::NoSymbol)?;
    Ok((token.text_range(), name))
}

/// Rename the symbol at `offset` to `new_name`.
pub fn rename(
    db: &dyn Db,
    file: SourceFile,
    offset: TextSize,
    new_name: &str,
) -> Result<RefactoringTransaction, RenameError> {
    let (symbol, family) = renamable(db, file, offset)?;
    let view = symbol_view(db, file);
    let language = declaring_language(db, &symbol).unwrap_or(file.language(db));
    if !is_identifier(new_name, language) {
        return Err(RenameError::InvalidName(new_name.into()));
    }
    if let Some(existing) = family.iter().find_map(|member| {
        let declaring_view = def_target(db, member)
            .and_then(|location| db.lookup_file(location.file))
            .map_or(view, |source| symbol_view(db, source));
        conflict(db, declaring_view, member, new_name)
    }) {
        return Err(RenameError::Conflict {
            conflicting_with: existing,
        });
    }
    let mut ranges: Vec<(FileId, TextRange)> = std::iter::once(symbol)
        .chain(record_component_family(db, view, &symbol))
        .flat_map(|member| find_references(db, &member, true))
        .map(|r| (r.file, r.range))
        .collect();
    // Find references includes only the selected declaration. Add the
    // declarations of every override, including siblings in other modules.
    for other in family {
        if other != symbol
            && let Some(target) = def_target(db, &other)
        {
            ranges.push((target.file, target.focus_range));
        }
    }
    let mut file_rename = None;
    if let DefKind::Type(tid) = &symbol {
        for constructor in constructors(db, view, *tid) {
            if let Some(target) = def_target(db, &DefKind::Constructor(constructor)) {
                ranges.push((target.file, target.focus_range));
            }
        }
        file_rename = class_file_rename(db, *tid, new_name);
    }
    ranges.sort_by_key(|(f, r)| (*f, r.start()));
    ranges.dedup();
    if let Some(existing) = shadowing(db, &symbol, new_name, &ranges) {
        return Err(RenameError::Conflict {
            conflicting_with: existing,
        });
    }
    let spellings = Spellings::of(db, &symbol).ok_or(RenameError::NoSymbol)?;
    let old_name = spellings.own().clone();
    let mut transaction =
        RefactoringTransaction::new(format!("Rename '{old_name}' to '{new_name}'"));
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
        let id = group[0].0;
        if let Some(source) = db.lookup_file(id) {
            text_occurrences(db, source, &symbol, &old_name, new_name, &mut transaction)?;
        }
    }
    for (file, range) in ranges {
        // A reference in a file the workspace no longer has refuses the
        // whole rename, which a skipped file would leave half done.
        let source = db
            .lookup_file(file)
            .ok_or(RenameError::Edit(TransactionError::MissingFile(file)))?;
        let spelled = source
            .content(db)
            .get(usize::from(range.start())..usize::from(range.end()))
            .unwrap_or_default()
            .to_owned();
        let root = vlie_parser::SyntaxNode::new_root(
            vlie_parser::queries::full_cst(db, source).green().clone(),
        );
        let language = source.language(db);
        let site = match crate::navigation::identifier_at(&root, range.start()) {
            Some(token) => UseSite::of(&token, language),
            None if language == Language::Java => UseSite::Java,
            None => UseSite::Kotlin,
        };
        // A pinned JVM name keeps its text, so its range gets no edit.
        let Some(text) = spellings
            .after(&spelled, site, new_name)
            .map_err(|reason| RenameError::NotRenamable { reason })?
        else {
            continue;
        };
        transaction
            .edit(db, file, range, text)
            .map_err(RenameError::Edit)?;
    }
    if let Some((file, name)) = file_rename {
        // The file's new name renames its facade class, which Java names.
        if let Some(source) = db.lookup_file(file) {
            for (file, range, text) in facade_edits(db, source, &name) {
                transaction
                    .edit(db, file, range, text)
                    .map_err(RenameError::Edit)?;
            }
        }
        transaction.move_file(file, name);
    }
    transaction.validate(db).map_err(RenameError::Edit)
}

/// The symbol at `offset`, when rename accepts it.
fn renamable<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Result<(DefKind<'db>, Vec<DefKind<'db>>), RenameError> {
    if !crate::semantic(db) {
        return Err(UNANALYZED);
    }
    let symbol = symbol_at(db, file, offset).ok_or(RenameError::NoSymbol)?;
    let view = symbol_view(db, file);
    match &symbol {
        DefKind::Local { .. }
        | DefKind::Type(_)
        | DefKind::Function(_)
        | DefKind::Field(_)
        | DefKind::Property(_)
        | DefKind::Constructor(_) => {}
        _ => return Err(RenameError::NoSymbol),
    }
    let family = crate::references::override_family(db, &symbol);
    for member in &family {
        let id = match member {
            DefKind::Local { body_owner, .. } => body_owner.file(db),
            _ => {
                def_target(db, member)
                    .ok_or(RenameError::NotRenamable {
                        reason: "a library declaration or its override",
                    })?
                    .file
            }
        };
        let source = db.lookup_file(id).ok_or(RenameError::NoSymbol)?;
        if db
            .module_assignments()
            .is_some_and(|ma| ma.is_generated(db, source))
            || plugin_declaration(db, source, member)
        {
            return Err(RenameError::NotRenamable {
                reason: "a generated declaration",
            });
        }
        if let DefKind::Function(method) = member
            && let Some(reason) = reserved_method(db, view, *method)
        {
            return Err(RenameError::NotRenamable { reason });
        }
    }
    if let DefKind::Constructor(member) = symbol {
        let owner = DefKind::Type(member.owner);
        return Ok((owner, vec![owner]));
    }
    Ok((symbol, family))
}

/// A plugin can point at the source that caused a member to exist. Editing
/// that span would rename a different declaration.
fn plugin_declaration(db: &dyn Db, source: SourceFile, symbol: &DefKind<'_>) -> bool {
    if source.language(db) != Language::Java {
        return false;
    }
    let (owner, member) = match symbol {
        DefKind::Type(owner) => (*owner, None),
        DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Function(m)
        | DefKind::Constructor(m) => (m.owner, Some(m.index)),
        _ => return false,
    };
    let declarations = vlie_def::extensions::java_declarations(db, source);
    if declarations.synthetic_members().is_empty() {
        return false;
    }
    let Some(loc) = vlie_def::locate_class_path(&declarations.tree, &owner.fqn(db).class_path)
    else {
        return false;
    };
    let mut parent = vlie_def::ItemLoc::top_level(loc.top_level);
    for &index in &loc.nesting {
        if declarations.synthetic(&parent, index).is_some() {
            return true;
        }
        parent = parent.nested(index);
    }
    member.is_some_and(|index| declarations.synthetic(&loc, index).is_some())
}

/// The other declarations a record component's name belongs to, when
/// `symbol` is one of them: its field, its accessor, implicit or explicit,
/// and the parameter of an explicit canonical constructor, which must carry
/// the component's name (JLS 8.10.3, 8.10.4).
fn record_component_family<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<DefKind<'db>> {
    let (DefKind::Field(member) | DefKind::Function(member)) = symbol else {
        return Vec::new();
    };
    let owner = member.owner;
    let decl = type_decl(db, view, owner);
    // Only the field and the accessor, which takes no parameter, stand for
    // the component; an overload of the accessor's name is another method.
    if matches!(symbol, DefKind::Function(_))
        && decl.member_param_count(db, member.index) != Some(0)
    {
        return Vec::new();
    }
    let Some(name) = decl.member(db, member.index).map(|m| m.name) else {
        return Vec::new();
    };
    let named = |kind: fn(&MemberDeclKind) -> bool| {
        decl.members_by_name(db, &name)
            .iter()
            .filter(|m| kind(&m.kind))
            .map(|m| MemberId::new(owner, m.member_index))
            .collect::<Vec<_>>()
    };
    let Some(field) = named(|k| matches!(k, MemberDeclKind::Field { .. }))
        .into_iter()
        .next()
    else {
        return Vec::new();
    };
    let Some(location) = def_location(db, &DefKind::Field(field)) else {
        return Vec::new();
    };
    let Some(component) = crate::navigation::header_parameter(db, field, &location) else {
        return Vec::new();
    };
    let arity = component.parent().map_or(0, |list| {
        list.children()
            .filter(|c| c.kind() == vlie_common::SyntaxKind::RECORD_COMPONENT)
            .count()
    });
    let mut family = vec![DefKind::Field(field)];
    family.extend(
        named(|k| matches!(k, MemberDeclKind::Method { .. }))
            .into_iter()
            .filter(|m| decl.member_param_count(db, m.index) == Some(0))
            .map(DefKind::Function),
    );
    for constructor in constructors(db, view, owner) {
        if decl.member_param_count(db, constructor.index) != Some(arity) {
            continue;
        }
        if let Some(parameter) = canonical_parameter(db, constructor, &name) {
            family.push(parameter);
        }
    }
    family.retain(|kind| kind != symbol);
    family
}

/// The parameter named `name` of the explicit constructor `constructor`, as
/// the local it declares; `None` for a constructor the header implies.
fn canonical_parameter<'db>(
    db: &'db dyn Db,
    constructor: MemberId<'db>,
    name: &vlie_def::Name,
) -> Option<DefKind<'db>> {
    let target = def_target(db, &DefKind::Constructor(constructor))?;
    let source = db.lookup_file(target.file)?;
    let root = vlie_parser::SyntaxNode::new_root(
        vlie_parser::queries::full_cst(db, source).green().clone(),
    );
    let node = root
        .token_at_offset(target.focus_range.start())
        .right_biased()?
        .parent_ancestors()
        .find(|n| n.kind() == vlie_common::SyntaxKind::CONSTRUCTOR_DECL)
        .filter(|n| {
            crate::navigation::header_name(n).map(|t| t.text_range()) == Some(target.focus_range)
        })?;
    let parameter = node
        .children()
        .filter(|c| c.kind() == vlie_common::SyntaxKind::PARAM_LIST)
        .flat_map(|list| list.children())
        .filter_map(|param| crate::navigation::header_name(&param))
        .find(|token| token.text() == name.as_str())?;
    symbol_at(db, source, parameter.text_range().start())
}

/// `main` and `toString`, which the JVM and the standard library call by
/// name (REQ-1454).
fn reserved_method<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    method: MemberId<'db>,
) -> Option<&'static str> {
    let found = type_decl(db, view, method.owner).member(db, method.index)?;
    match found.name.as_str() {
        "main" if found.modifiers.contains(Modifiers::STATIC) => Some("a program's `main`"),
        "main" if type_decl(db, view, method.owner).is_kotlin_file_facade(db) => {
            Some("a program's `main`")
        }
        "toString" => Some("`toString`, which the standard library calls"),
        _ => None,
    }
}

fn declaring_language(db: &dyn Db, symbol: &DefKind<'_>) -> Option<Language> {
    let file = match symbol {
        DefKind::Local { body_owner, .. } => body_owner.file(db),
        _ => def_location(db, symbol)?.file,
    };
    Some(db.lookup_file(file)?.language(db))
}

/// The name already declared where `symbol` is that `new_name` would clash
/// with: a member of the same kind and arity in the same type, a type of the
/// same package, or a local of the same body.
fn conflict<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
    new_name: &str,
) -> Option<SmolStr> {
    match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            body.body
                .bindings
                .iter()
                .any(|(id, b)| {
                    id != *binding && b.name == new_name && scopes_overlap(&body, id, *binding)
                })
                .then(|| new_name.into())
        }
        DefKind::Type(tid) => {
            let fqn = tid.fqn(db);
            let taken = if fqn.class_path.len() == 1 {
                !vlie_def::ScopedTypeIndex::new(db, def_location(db, symbol)?.file)
                    .lookup(&fqn.package, new_name)
                    .is_empty()
            } else {
                let parent: Box<[SmolStr]> = fqn.class_path[..fqn.class_path.len() - 1].into();
                let parent = vlie_salsa::TypeId::new(
                    db,
                    tid.origin(db),
                    vlie_salsa::FqName::new(fqn.package, parent),
                );
                vlie_def::declared_nested_type_id(db, parent, new_name).is_some()
            };
            taken.then(|| new_name.into())
        }
        DefKind::Function(m) | DefKind::Field(m) | DefKind::Property(m) => {
            let decl = type_decl(db, view, m.owner);
            let this = decl.member(db, m.index)?;
            // Two methods of one class clash when their parameters erase
            // alike (JLS 8.4.2). A type variable erases to its leftmost
            // bound, or `Object`. A parameter whose erasure doesn't resolve
            // otherwise is compared as written, and two that neither
            // resolves nor spells count as alike, so an unsure rename is
            // refused.
            let parameters = |index| {
                let types = crate::moniker::param_type_refs(db, view, m.owner, index);
                crate::moniker::param_erasures(db, view, m.owner, index)
                    .into_iter()
                    .zip(types)
                    .map(|(erasure, ty)| {
                        let erasure = erasure.or_else(|| match &ty {
                            vlie_def::TypeRef::Named { name, .. } => {
                                crate::moniker::type_variable_erasure(
                                    db,
                                    m.owner,
                                    index,
                                    name.as_str(),
                                )
                            }
                            _ => None,
                        });
                        (erasure, ty)
                    })
                    .collect::<Vec<_>>()
            };
            let mine = parameters(m.index);
            let same_erasure = |d: &vlie_def::MemberDecl| {
                let theirs = parameters(d.member_index);
                theirs.len() == mine.len()
                    && mine
                        .iter()
                        .zip(&theirs)
                        .all(|((a, a_ref), (b, b_ref))| match (a, b) {
                            (Some(a), Some(b)) => a == b,
                            _ => match (written_erasure(a_ref), written_erasure(b_ref)) {
                                (Some(a), Some(b)) => a == b,
                                _ => true,
                            },
                        })
            };
            decl.members_by_name(db, &vlie_def::Name::new(new_name))
                .iter()
                .find(|d| match (&this.kind, &d.kind) {
                    (MemberDeclKind::Method { .. }, MemberDeclKind::Method { .. }) => {
                        same_erasure(d)
                    }
                    (MemberDeclKind::Method { .. }, _) | (_, MemberDeclKind::Method { .. }) => {
                        false
                    }
                    _ => true,
                })
                .map(|d| d.name.as_str().into())
        }
        _ => None,
    }
}

/// The declaration `new_name` would hide from a simple name, or that would
/// hide `symbol` from one of its own references, which changes what the code
/// means (REQ-1452):
///
/// - a local renamed to `new_name` hides any other declaration a simple name
///   `new_name` after it in its body names, such as a field;
/// - a field or property renamed to `new_name` is hidden from each of its
///   simple-name uses that comes after a local `new_name` of the same body.
///
/// The HIR scope of each expression decides whether the binding reaches it.
fn shadowing<'db>(
    db: &'db dyn Db,
    symbol: &DefKind<'db>,
    new_name: &str,
    ranges: &[(FileId, TextRange)],
) -> Option<SmolStr> {
    match symbol {
        DefKind::Local {
            body_owner,
            binding,
        } => {
            let body = vlie_hir::function_body(db, *body_owner);
            let declared = body.source_map.binding_map_back.get(*binding)?.clone()?;
            let end = body
                .source_map
                .expr_map
                .keys()
                .map(|ptr| ptr.range.end())
                .max()?;
            let source = db.lookup_file(body_owner.file(db))?;
            let root = vlie_parser::SyntaxNode::new_root(
                vlie_parser::queries::full_cst(db, source).green().clone(),
            );
            let after = TextRange::new(declared.range.end(), end.max(declared.range.end()));
            // A method keeps its own namespace, so only a variable is hidden.
            simple_names(&root, after, new_name)
                .filter(|token| visible_in_expression(&body, *binding, token.text_range()))
                .filter_map(|token| symbol_at(db, source, token.text_range().start()))
                .any(|named| {
                    named != *symbol
                        && matches!(
                            named,
                            DefKind::Field(_) | DefKind::Property(_) | DefKind::Local { .. }
                        )
                })
                .then(|| new_name.into())
        }
        DefKind::Field(_) | DefKind::Property(_) => {
            for &(file, range) in ranges {
                let Some(source) = db.lookup_file(file) else {
                    continue;
                };
                let root = vlie_parser::SyntaxNode::new_root(
                    vlie_parser::queries::full_cst(db, source).green().clone(),
                );
                if !crate::navigation::identifier_at(&root, range.start())
                    .is_some_and(|token| is_simple_name(&token))
                {
                    continue;
                }
                let hidden = crate::navigation::file_bodies(db, source)
                    .into_iter()
                    .any(|func| {
                        let body = vlie_hir::function_body(db, func);
                        body.source_map.binding_map_back.iter().any(|(id, ptr)| {
                            ptr.as_ref().is_some_and(|ptr| {
                                body.body.bindings[id].name == new_name
                                    && ptr.range.end() <= range.start()
                                    && visible_in_expression(&body, id, range)
                            })
                        })
                    });
                if hidden {
                    return Some(new_name.into());
                }
            }
            None
        }
        _ => None,
    }
}

fn in_scope<'db>(
    body: &vlie_hir::BodyWithSourceMap<'db>,
    binding: vlie_hir::BindingId<'db>,
    scope: vlie_hir::ScopeIdx<'db>,
) -> bool {
    std::iter::successors(Some(scope), |&i| body.scopes.scopes[i].parent)
        .any(|i| body.scopes.scopes[i].bindings.contains(&binding))
}

fn visible_in_expression<'db>(
    body: &vlie_hir::BodyWithSourceMap<'db>,
    binding: vlie_hir::BindingId<'db>,
    range: TextRange,
) -> bool {
    body.source_map
        .binding_name_range(binding)
        .is_some_and(|name| name.end() <= range.start())
        && body
            .source_map
            .expr_map
            .iter()
            .filter(|(ptr, _)| ptr.range.contains_range(range))
            .min_by_key(|(ptr, _)| ptr.range.len())
            .and_then(|(_, expr)| body.scopes.expr_scopes.get(expr))
            .is_some_and(|&scope| in_scope(body, binding, scope))
}

fn scopes_overlap<'db>(
    body: &vlie_hir::BodyWithSourceMap<'db>,
    a: vlie_hir::BindingId<'db>,
    b: vlie_hir::BindingId<'db>,
) -> bool {
    let at = |id| {
        body.source_map
            .binding_name_range(id)
            .map(|name| name.start())
    };
    let (earlier, later) = if at(a) < at(b) { (a, b) } else { (b, a) };
    body.scopes
        .scopes
        .iter()
        .any(|(scope, data)| data.bindings.contains(&later) && in_scope(body, earlier, scope))
}

/// The identifiers spelled `name` in `range` of `root` that stand alone,
/// with no receiver or qualifier before them.
fn simple_names<'a>(
    root: &'a vlie_parser::SyntaxNode,
    range: TextRange,
    name: &'a str,
) -> impl Iterator<Item = vlie_parser::SyntaxToken> + 'a {
    root.descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(move |token| {
            token.kind() == vlie_common::SyntaxKind::IDENT
                && token.text() == name
                && range.contains_range(token.text_range())
        })
        .filter(is_simple_name)
}

/// Whether `token` stands alone, with no `.`, `?.` or `::` before it, so a
/// local of its name would hide what it names.
fn is_simple_name(token: &vlie_parser::SyntaxToken) -> bool {
    let mut before = token.prev_token();
    while let Some(previous) = before.as_ref().filter(|t| t.kind().is_trivia()) {
        before = previous.prev_token();
    }
    !before.is_some_and(|t| {
        matches!(
            t.kind(),
            vlie_common::SyntaxKind::DOT
                | vlie_common::SyntaxKind::SAFE_DOT
                | vlie_common::SyntaxKind::COLON_COLON
        )
    })
}

/// The erasure of `ty` as the source spells it, without type arguments, for
/// a parameter whose type doesn't resolve; `None` for a form it can't spell.
fn written_erasure(ty: &vlie_def::TypeRef) -> Option<String> {
    match ty {
        vlie_def::TypeRef::Named {
            qualifier, name, ..
        } => Some(
            qualifier
                .iter()
                .chain(std::iter::once(name))
                .map(|segment| segment.as_str())
                .collect::<Vec<_>>()
                .join("."),
        ),
        vlie_def::TypeRef::Array { element } => written_erasure(element).map(|e| e + "[]"),
        vlie_def::TypeRef::Primitive(primitive) => Some(format!("{primitive:?}")),
        _ => None,
    }
}

fn constructors<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    owner: vlie_salsa::TypeId<'db>,
) -> Vec<MemberId<'db>> {
    type_decl(db, view, owner)
        .members(db)
        .iter()
        .filter(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

/// The new name of the file a top-level class is named after: a Java
/// class's file always is, and a Kotlin file only when it holds that class
/// under the file's own name.
fn class_file_rename(
    db: &dyn Db,
    tid: vlie_salsa::TypeId<'_>,
    new_name: &str,
) -> Option<(FileId, String)> {
    let fqn = tid.fqn(db);
    let DeclOrigin::Source(file) = tid.origin(db) else {
        return None;
    };
    if fqn.class_path.len() != 1 {
        return None;
    }
    let source = db.lookup_file(file)?;
    let path = source.path(db);
    let stem_start = path.rfind('/').map_or(0, |i| i + 1);
    let (stem, extension) = path[stem_start..].rsplit_once('.')?;
    (stem == fqn.class_path[0].as_str()).then(|| (file, format!("{new_name}.{extension}")))
}

/// The facade class of the Kotlin file `file` and the name it takes once
/// the file is named `file_name` (ADR-0439), or `None` when the file has no
/// facade or the name stays, as `@file:JvmName` keeps it.
pub(crate) fn renamed_facade<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    file_name: &str,
) -> Option<(vlie_salsa::TypeId<'db>, SmolStr)> {
    let facade = vlie_def::source_facade(db, file)?;
    let renamed =
        vlie_def::jvm_names::facade_class(vlie_def::queries::item_tree(db, file), file_name)?;
    let old = fqn_name(db, facade)?;
    (!renamed.pinned && renamed.name != old).then_some((facade, renamed.name))
}

/// The edits that follow the facade class of `file` to the name it takes
/// once the file is named `file_name`: every Java name of it, imports
/// included.
pub(crate) fn facade_edits(
    db: &dyn Db,
    file: SourceFile,
    file_name: &str,
) -> Vec<(FileId, TextRange, SmolStr)> {
    let Some((facade, new_name)) = renamed_facade(db, file, file_name) else {
        return Vec::new();
    };
    let Some(old) = fqn_name(db, facade) else {
        return Vec::new();
    };
    find_references(db, &DefKind::Type(facade), false)
        .into_iter()
        .filter(|r| {
            db.lookup_file(r.file).is_some_and(|source| {
                source
                    .content(db)
                    .get(std::ops::Range::<usize>::from(r.range))
                    == Some(old.as_str())
            })
        })
        .map(|r| (r.file, r.range, new_name.clone()))
        .collect()
}

fn fqn_name(db: &dyn Db, tid: vlie_salsa::TypeId<'_>) -> Option<SmolStr> {
    tid.fqn(db).class_path.last().cloned()
}

mod identifier;
mod occurrences;
pub use identifier::is_identifier;
use occurrences::text_occurrences;

#[cfg(test)]
mod tests;
