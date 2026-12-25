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
    for (symbol, family) in renamable(db, file, offset)? {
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
    let title = format!("Rename '{}' to '{new_name}'", first.spellings.own());
    let mut transaction = RefactoringTransaction::new(title);
    // A name two targets share, which a compound write is, is edited once.
    let mut edited: FxHashSet<(FileId, TextRange)> = FxHashSet::default();
    for target in &targets {
        rename_uses(db, file, target, first, &mut edited, &mut transaction)?;
    }
    transaction.validate(db).map_err(RenameError::Edit)
}

/// Add the edits that rename `target`, whose rename starts in `file`, to
/// `transaction`, except those of the names in `edited`. `getter` is the
/// first target, which decides the new name of a property that both spell.
fn rename_uses<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    target: &Renamed<'db>,
    getter: &Renamed<'db>,
    edited: &mut FxHashSet<(FileId, TextRange)>,
    transaction: &mut RefactoringTransaction,
) -> Result<(), RenameError> {
    let Renamed {
        symbol,
        family,
        new_name,
        spellings,
    } = target;
    let view = symbol_view(db, file);
    let language = declaring_language(db, symbol).unwrap_or(file.language(db));
    if !is_identifier(new_name, language) {
        return Err(RenameError::InvalidName(new_name.clone()));
    }
    let names = FamilyNames::new(db, view, *symbol, family, new_name, language)?;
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
    let mut ranges: Vec<_> = renamed_references(db, view, *symbol)
        .map(|(r, resolved)| (r.file, r.range, resolved))
        .collect();
    // Find references includes only the selected declaration. Add the
    // declarations of every override, including siblings in other modules.
    for other in family {
        if other != symbol
            && let Some(target) = def_target(db, other)
        {
            ranges.push((target.file, target.focus_range, *other));
        }
    }
    let mut file_rename = None;
    if let DefKind::Type(tid) = symbol {
        for constructor in constructors(db, view, *tid) {
            if let Some(target) = def_target(db, &DefKind::Constructor(constructor))
                && db
                    .lookup_file(target.file)
                    .is_some_and(|file| file.language(db) == Language::Java)
            {
                ranges.push((target.file, target.focus_range, *symbol));
            }
        }
        file_rename = class_file_rename(db, *tid, new_name);
    }
    ranges.sort_by_key(|(f, r, _)| (*f, r.start()));
    ranges.dedup_by_key(|(f, r, _)| (*f, *r));
    let shadowed = family
        .iter()
        .find(|m| matches!(m, DefKind::Property(_)))
        .unwrap_or(symbol);
    let positions: Vec<_> = ranges
        .iter()
        .filter(|&&(file, range, member)| {
            if !matches!(shadowed, DefKind::Property(_)) {
                return true;
            }
            let Some(source) = db.lookup_file(file) else {
                return false;
            };
            if source.language(db) == Language::Java {
                return false;
            }
            if matches!(member, DefKind::Property(_)) {
                return true;
            }
            let root = vlie_parser::queries::full_cst(db, source).cst();
            crate::navigation::identifier_at(&root, range.start())
                .is_some_and(|token| use_site(db, source, &token) == UseSite::KotlinProperty)
        })
        .map(|&(file, range, _)| (file, range))
        .collect();
    if let Some(existing) = shadowing(db, shadowed, names.after(shadowed), &positions) {
        return Err(RenameError::Conflict {
            conflicting_with: existing,
        });
    }
    for group in ranges.chunk_by(|a, b| a.0 == b.0) {
        let id = group[0].0;
        if let Some(source) = db.lookup_file(id) {
            text_occurrences(db, source, symbol, spellings.own(), new_name, transaction)?;
        }
    }
    for (file, range, resolved) in ranges {
        if !edited.insert((file, range)) {
            continue;
        }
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
        let site = match crate::navigation::identifier_at(&root, range.start()) {
            Some(token) => use_site(db, source, &token),
            None if source.language(db) == Language::Java => UseSite::Java,
            // The Kotlin short-template reference has a name range but no
            // identifier token; it reads the value of the property.
            None => UseSite::KotlinProperty,
        };
        let member_spellings;
        let use_spellings = if resolved == *symbol {
            spellings
        } else {
            member_spellings = Spellings::of(db, &resolved).ok_or(RenameError::NoSymbol)?;
            &member_spellings
        };
        // Both accessors spell a property, so it takes one name: that of the
        // Kotlin property in the family, or else the one the getter gives.
        let as_property = site == UseSite::KotlinProperty;
        let renamed = if as_property
            && use_spellings.names_property(&spelled)
            && let Some(property) = names.property()
        {
            Ok(Some(property.clone()))
        } else if as_property && getter.spellings.names_property(&spelled) {
            getter.spellings.after(&spelled, site, &getter.new_name)
        } else {
            use_spellings.after(&spelled, site, names.after(&resolved))
        };
        // A pinned JVM name keeps its text, so its range gets no edit.
        let Some(text) = renamed.map_err(|reason| RenameError::NotRenamable { reason })? else {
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
    Ok(())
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

mod conflicts;
mod identifier;
mod occurrences;
mod override_names;
use conflicts::conflict;
pub use identifier::is_identifier;
pub(crate) use identifier::kotlin_quoted;
use occurrences::text_occurrences;
use override_names::FamilyNames;

#[cfg(test)]
mod tests;
