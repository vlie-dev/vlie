// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Rename (SPC-0360): a symbol and every reference to it.
//!
//! The edits are find references' results with the declaration, so a
//! member's overrides and the members it overrides are renamed with it
//! (REQ-8604). Renaming a class renames its constructors too, and the file
//! of a top-level class the file is named after (REQ-8754). A Kotlin
//! function an operator calls keeps its name, because the operator finds it
//! by that name.

use rowan::{TextRange, TextSize};
use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_common::{FileId, Language};
use vlie_def::{MemberDeclKind, Modifiers};
use vlie_hir::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin, SourceFile};

use crate::navigation::{
    def_location, def_name, def_target, named_symbols_at, symbol_at, symbol_view, type_decl,
};
use crate::references::{
    ReferenceKind, ResolvedReference, find_references, find_references_with_members,
};
use crate::spelling::{Spellings, UseSite, use_site};
use crate::transaction::{RefactoringTransaction, TransactionError};

/// Why a rename or a file move is refused before `FullSemantic`: its edit
/// needs every reference, which only the analyzed workspace finds, and a
/// partial edit is never made (REQ-6047).
pub(crate) const UNANALYZED: RenameError = RenameError::NotRenamable {
    reason: "before the workspace is analyzed",
};

/// The refusal of a function that an operator calls, at any of its names and
/// at the operator (REQ-9929).
const CALLED_BY_OPERATOR: RenameError = RenameError::NotRenamable {
    reason: "a function an operator calls by its name",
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
    let symbols = renamable(db, file, offset)?;
    let (symbol, _) = symbols.first().ok_or(RenameError::NoSymbol)?;
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = vlie_parser::SyntaxNode::new_root(parse.green().clone());
    let token = crate::navigation::identifier_at(&root, offset)
        .filter(|token| !crate::navigation::constructor_keyword(token))
        .ok_or(RenameError::NoSymbol)?;
    let name = def_name(db, symbol_view(db, file), symbol).ok_or(RenameError::NoSymbol)?;
    Ok((token.text_range(), name))
}

/// Rename a resolved declaration through its written name. Synthetic members
/// can borrow another declaration's location, so verify the identity before
/// passing the position to the editor rename operations. Constructors share
/// the class name, and a record component shares the name of its accessor.
pub fn rename_declaration<'db>(
    db: &'db dyn Db,
    declaration: DefKind<'db>,
    new_name: &str,
) -> Result<RefactoringTransaction, RenameError> {
    if !crate::semantic(db) {
        return Err(UNANALYZED);
    }
    let declaration = match declaration {
        DefKind::Constructor(member) => DefKind::Type(member.owner),
        declaration => declaration,
    };
    let location = def_target(db, &declaration).ok_or(RenameError::NotRenamable {
        reason: "a library declaration or a declaration without a source name",
    })?;
    let file = db.lookup_file(location.file).ok_or(RenameError::NoSymbol)?;
    let offset = location.focus_range.start();
    let names = named_symbols_at(db, file, offset);
    let family = record_component_family(db, symbol_view(db, file), &declaration);
    if names.is_empty()
        || names
            .iter()
            .any(|name| *name != declaration && !family.contains(name))
    {
        return Err(RenameError::NotRenamable {
            reason: "a declaration without a written name of its own",
        });
    }
    prepare_rename(db, file, offset)?;
    rename(db, file, offset, new_name)
}

/// A symbol a rename changes, and the name it takes.
struct Renamed<'db> {
    symbol: DefKind<'db>,
    /// The symbol with every declaration that has to keep its name.
    family: Vec<DefKind<'db>>,
    new_name: SmolStr,
    spellings: Spellings,
}

/// Rename the symbol at `offset` to `new_name`.
///
/// The target of a Kotlin `++`, `--` or compound assignment to the property
/// of a Java getter names the getter and the setter, and the write needs
/// both. `new_name` is the getter's there, and the setter takes the name
/// Kotlin pairs with it: `getCount` for `getSize` renames `setSize` to
/// `setCount` (REQ-9971).
pub fn rename(
    db: &dyn Db,
    file: SourceFile,
    offset: TextSize,
    new_name: &str,
) -> Result<RefactoringTransaction, RenameError> {
    let mut targets: Vec<Renamed<'_>> = Vec::new();
    let found = renamable(db, file, offset)?;
    // Backticks typed around a Kotlin name are how source writes it, not
    // part of it.
    let new_name = match found.first() {
        Some((symbol, _))
            if declaring_language(db, symbol).is_some_and(|l| l != Language::Java) =>
        {
            vlie_parser::identifier_name(new_name)
        }
        _ => new_name,
    };
    for (symbol, family) in found {
        // A Kotlin property that overrides both accessors puts the setter in
        // the getter's family, which renames it already.
        if targets.iter().any(|target| target.family.contains(&symbol)) {
            continue;
        }
        let new_name = if targets.is_empty() {
            new_name.into()
        } else {
            vlie_def::jvm_names::setter_of_java_getter(new_name)
                .ok_or(RenameError::NotRenamable {
                    reason: crate::spelling::NOT_THE_SAME_ACCESSOR,
                })?
                .into()
        };
        let spellings = Spellings::of(db, &symbol).ok_or(RenameError::NoSymbol)?;
        targets.push(Renamed {
            symbol,
            family,
            new_name,
            spellings,
        });
    }
    let first = targets.first().ok_or(RenameError::NoSymbol)?;
    let first_language = declaring_language(db, &first.symbol).unwrap_or(file.language(db));
    if !is_identifier(&first.new_name, first_language) {
        return Err(RenameError::InvalidName(first.new_name.clone()));
    }
    if db.rename_options().rename_accessors
        && let DefKind::Field(field) = first.symbol
    {
        let view = symbol_view(db, file);
        for (symbol, new_name) in accessors::field_accessors(db, field, new_name) {
            if targets.iter().any(|target| target.family.contains(&symbol)) {
                continue;
            }
            let (symbol, family) = accepted(db, view, symbol)?;
            let spellings = Spellings::of(db, &symbol).ok_or(RenameError::NoSymbol)?;
            targets.push(Renamed {
                symbol,
                family,
                new_name,
                spellings,
            });
        }
    }
    let first = targets.first().ok_or(RenameError::NoSymbol)?;
    // Validate every derived declaration name before assembling any edit.
    let names = targets
        .iter()
        .map(|target| checked_names(db, file, target))
        .collect::<Result<Vec<_>, _>>()?;
    let title = format!("Rename '{}' to '{new_name}'", first.spellings.own());
    let mut transaction = RefactoringTransaction::new(title);
    // A name two targets share, which a compound write is, is edited once.
    let mut edited: FxHashSet<(FileId, TextRange)> = FxHashSet::default();
    for (target, names) in targets.iter().zip(&names) {
        rename_uses(
            db,
            file,
            target,
            &targets,
            names,
            &mut edited,
            &mut transaction,
        )?;
    }
    transaction.validate(db).map_err(RenameError::Edit)
}

/// Validate the new declared names of every member of one rename family.
fn checked_names<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    target: &Renamed<'db>,
) -> Result<FamilyNames<'db>, RenameError> {
    let Renamed {
        symbol,
        family,
        new_name,
        ..
    } = target;
    let view = symbol_view(db, file);
    let language = declaring_language(db, symbol).unwrap_or(file.language(db));
    if !is_identifier(new_name, language) {
        return Err(RenameError::InvalidName(new_name.clone()));
    }
    let names = FamilyNames::new(db, view, *symbol, family, new_name, language)?;
    // Backticks can write `class`, but its getter is `getClass`, which no
    // Kotlin property may override.
    if family
        .iter()
        .any(|member| matches!(member, DefKind::Property(_)) && names.after(member) == "class")
    {
        return Err(RenameError::InvalidName("class".into()));
    }
    if let Some(existing) = family.iter().find_map(|member| {
        let declaring_view = def_target(db, member)
            .and_then(|location| db.lookup_file(location.file))
            .map_or(view, |source| symbol_view(db, source));
        conflict(db, declaring_view, member, names.after(member))
    }) {
        return Err(RenameError::Conflict {
            conflicting_with: existing,
        });
    }
    Ok(names)
}

/// A symbol with the family of declarations that share its name.
type WithFamily<'db> = (DefKind<'db>, Vec<DefKind<'db>>);

/// The symbols at `offset`, each with its family, when rename accepts them:
/// one, or the getter and the setter a compound write names.
fn renamable<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    offset: TextSize,
) -> Result<Vec<WithFamily<'db>>, RenameError> {
    if !crate::semantic(db) {
        return Err(UNANALYZED);
    }
    let symbols = named_symbols_at(db, file, offset);
    if symbols.is_empty() {
        // An operator has no name of its own to edit.
        return Err(match symbol_at(db, file, offset) {
            Some(_) => CALLED_BY_OPERATOR,
            None => RenameError::NoSymbol,
        });
    }
    symbols
        .into_iter()
        .map(|symbol| accepted(db, symbol_view(db, file), symbol))
        .collect()
}

/// `symbol` with its family, when rename accepts it.
fn accepted<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> Result<WithFamily<'db>, RenameError> {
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
        if vlie_salsa::is_generated(db, source) || plugin_declaration(db, source, member) {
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
    // `a + b` calls a function of the name `plus` and no other. Only a
    // function of such a name is searched for the operators that call it.
    let is_convention = def_name(db, view, &symbol).is_some_and(|name| {
        vlie_resolve::ConventionName::from_name(&name).is_some()
            || vlie_resolve::is_component_name(&name)
    });
    if is_convention
        && renamed_references(db, view, symbol).any(|(r, _)| r.kind == ReferenceKind::Operator)
    {
        return Err(CALLED_BY_OPERATOR);
    }
    Ok((symbol, family))
}

/// The declarations and uses that a rename of `symbol` edits, with those of
/// the record members it stands for, each with the member it names.
fn renamed_references<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: DefKind<'db>,
) -> impl Iterator<Item = ResolvedReference<'db>> {
    std::iter::once(symbol)
        .chain(record_component_family(db, view, &symbol))
        .flat_map(move |member| {
            let mut found = Vec::new();
            let member = std::slice::from_ref(&member);
            find_references_with_members(db, member, true, &mut |batch| {
                found.extend_from_slice(batch);
            });
            found
        })
}

/// A plugin can point at the source that caused a member to exist. Editing
/// that span would rename a different declaration.
pub(crate) fn plugin_declaration(db: &dyn Db, source: SourceFile, symbol: &DefKind<'_>) -> bool {
    let (owner, member) = match symbol {
        DefKind::Type(owner) => (*owner, None),
        DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Function(m)
        | DefKind::Constructor(m) => (m.owner, Some(m.index)),
        _ => return false,
    };
    if source.language(db) != Language::Java {
        let tree = vlie_def::extensions::source_declarations(db, source);
        let Some(class) = vlie_def::class_item_for_fqn(tree, &owner.fqn(db)) else {
            return false;
        };
        return class.modifiers.contains(vlie_def::Modifiers::SYNTHETIC)
            || member.is_some_and(|index| {
                class
                    .members
                    .get(index as usize)
                    .is_some_and(vlie_def::MemberItem::is_generated)
            });
    }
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
    let node = vlie_parser::positioning::token_at_offset(&root, target.focus_range.start())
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
        .find(|token| crate::navigation::names(token, name.as_str()))?;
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
            for group in ranges.chunk_by(|a, b| a.0 == b.0) {
                db.unwind_if_revision_cancelled();
                let file = group[0].0;
                let Some(source) = db.lookup_file(file) else {
                    continue;
                };
                let root = vlie_parser::SyntaxNode::new_root(
                    vlie_parser::queries::full_cst(db, source).green().clone(),
                );
                let simple: Vec<TextRange> = group
                    .iter()
                    .map(|&(_, range)| range)
                    .filter(|range| {
                        crate::navigation::identifier_at(&root, range.start())
                            .is_some_and(|token| is_simple_name(&token))
                    })
                    .collect();
                if simple.is_empty() {
                    continue;
                }
                for func in crate::navigation::file_bodies(db, source) {
                    db.unwind_if_revision_cancelled();
                    let body = vlie_hir::function_body(db, func);
                    let matching_bindings: Vec<_> = body
                        .source_map
                        .binding_map_back
                        .iter()
                        .filter_map(|(id, ptr)| {
                            let ptr = ptr.as_ref()?;
                            (body.body.bindings[id].name == new_name)
                                .then_some((id, ptr.range.end()))
                        })
                        .collect();
                    if matching_bindings.is_empty() {
                        continue;
                    }
                    for &range in &simple {
                        if matching_bindings.iter().any(|&(id, end)| {
                            end <= range.start() && visible_in_expression(&body, id, range)
                        }) {
                            return Some(new_name.into());
                        }
                    }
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
    body.scopes
        .enclosing(scope)
        .any(|(_, data)| data.bindings.contains(&binding))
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
                && crate::navigation::names(token, name)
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
    let stem_start = path.rfind(['/', '\\']).map_or(0, |i| i + 1);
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

mod accessors;
mod conflicts;
mod edits;
mod identifier;
mod occurrences;
mod override_names;
use conflicts::conflict;
use edits::rename_uses;
pub use identifier::is_identifier;
pub(crate) use identifier::kotlin_quoted;
use occurrences::text_occurrences;
use override_names::FamilyNames;

#[cfg(test)]
mod kotlin_spelling_tests;
#[cfg(test)]
mod tests;
