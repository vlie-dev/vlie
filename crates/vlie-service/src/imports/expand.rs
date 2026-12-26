// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `refactor.rewrite` actions that spell out a Java import (SPC-0370):
//! an on-demand import becomes the single imports the file uses from it, and
//! a statically imported member's uses become qualified references.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_common::{Language, SyntaxKind};
use vlie_hir::DefKind;
use vlie_parser::{SyntaxNode, SyntaxToken};
use vlie_resolve::{FileImportMap, Namespace, ResolvedName};
use vlie_salsa::{Db, SourceFile, TypeId};

use super::resolution::{
    Decl, Supplier, declarations, looked_up_names, map_of, root_of, same_meaning,
    unqualified_identifiers, used_names,
};
use super::{ImportBlock, ImportGroup, declares_top_level};
use crate::fixes::{ActionKind, FixData, FixProvider};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// The index of the import `range` touches, with the block and its
/// declarations.
fn import_at(db: &dyn Db, file: SourceFile, range: TextRange) -> Option<(ImportBlock, usize)> {
    let block = ImportBlock::of(db, file);
    let index = block.imports().iter().position(|import| {
        import.statement.start() <= range.start() && range.end() <= import.statement.end()
    })?;
    Some((block, index))
}

/// Replaces one on-demand import with what the file uses from it.
pub(crate) struct ExpandOnDemandImport;

/// The rewrite of the on-demand import at `index`.
struct Expansion {
    block: ImportBlock,
    index: usize,
    /// The paths of the single imports that replace it.
    singles: Vec<SmolStr>,
}

/// The rewrite of the import `range` touches, or `None` when it isn't an
/// on-demand one, what it supplies is unknown, or some name of the file would
/// mean something else afterwards.
fn expansion(db: &dyn Db, file: SourceFile, range: TextRange) -> Option<Expansion> {
    let (block, index) = import_at(db, file, range)?;
    let decls = declarations(&block);
    let wildcard = decls.get(index)?;
    if !wildcard.is_on_demand() || wildcard.group == ImportGroup::Module {
        return None;
    }
    let supplier = Supplier::new(db, file, wildcard)?;
    let root = root_of(db, file);
    let full = map_of(db, file, &decls);
    let mut supplied: Vec<SmolStr> = used_names(db, file, &root)
        .into_iter()
        .filter(|name| supplier.supplies(db, &full, name))
        .collect();
    supplied.sort_unstable();
    let owner = wildcard.path.strip_suffix(".*")?;
    let singles: Vec<SmolStr> = supplied
        .iter()
        .map(|name| format_smolstr!("{owner}.{name}"))
        .collect();
    let group = wildcard.group;
    let mut after: Vec<Decl> = decls.clone();
    after.remove(index);
    after.extend(singles.iter().map(|path| Decl::new(group, path.clone())));
    same_meaning(
        db,
        &looked_up_names(&root),
        &full,
        &map_of(db, file, &after),
    )
    .then_some(Expansion {
        block,
        index,
        singles,
    })
}

impl FixProvider for ExpandOnDemandImport {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("expand-on-demand-import")
    }

    fn offer_range(
        &self,
        db: &dyn Db,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, FixData)> {
        let Some(expansion) = expansion(db, file, range) else {
            return Vec::new();
        };
        let Some(import) = expansion.block.imports().get(expansion.index) else {
            return Vec::new();
        };
        let title = if expansion.singles.is_empty() {
            format!("Remove unused import '{}'", import.path)
        } else {
            format!("Replace '{}' with single imports", import.path)
        };
        let data = FixData::ExpandOnDemandImport {
            start: import.statement.start().into(),
            end: import.statement.end().into(),
        };
        vec![(title, data)]
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let &FixData::ExpandOnDemandImport { start, end } = data else {
            return None;
        };
        Some(rewrite_on_demand(db, file, start, end, options))
    }
}

fn rewrite_on_demand(
    db: &dyn Db,
    file: SourceFile,
    start: u32,
    end: u32,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let stale = || TransactionError::StaleContent(file.file_id(db));
    let range = range_of(start, end).ok_or_else(stale)?;
    let expansion = expansion(db, file, range).ok_or_else(stale)?;
    let text = file.content(db);
    let edit = if expansion.singles.is_empty() {
        expansion
            .block
            .edit(text, &[expansion.index], &[], options.imports)
    } else {
        let repath: Vec<(usize, SmolStr)> = expansion
            .singles
            .into_iter()
            .map(|path| (expansion.index, path))
            .collect();
        expansion
            .block
            .edit_repathing(text, &[], &[], &repath, options.imports)
    };
    let mut transaction = RefactoringTransaction::new("Expand on-demand import");
    let (range, insert) = edit.ok_or_else(stale)?;
    normalized(db, file, &mut transaction, range, insert, options)?;
    transaction.validate(db)
}

fn range_of(start: u32, end: u32) -> Option<TextRange> {
    (start <= end).then(|| TextRange::new(start.into(), end.into()))
}

fn normalized(
    db: &dyn Db,
    file: SourceFile,
    transaction: &mut RefactoringTransaction,
    range: TextRange,
    insert: String,
    options: &FormatOptions,
) -> Result<(), TransactionError> {
    let (range, insert) = crate::formatting::normalize_generated_edit(
        file.content(db),
        range,
        insert,
        file.language(db),
        options,
    );
    transaction.edit(db, file.file_id(db), range, insert)
}

/// Replaces the uses of a statically imported member with qualified
/// references.
pub(crate) struct ExpandStaticImport;

/// The rewrite of the uses of some statically imported names.
struct Qualification {
    block: ImportBlock,
    /// What goes in front of which use.
    qualified: Vec<(TextRange, SmolStr)>,
    /// The imports no use needs afterwards.
    remove: Vec<usize>,
    /// The types the qualifiers need imported.
    add: Vec<SmolStr>,
    title: String,
}

/// A static import with what it offers.
struct Source<'db> {
    index: usize,
    decl: Decl,
    supplier: Supplier<'db>,
    /// The type the import reads from, as written.
    owner: TypeId<'db>,
}

fn static_sources<'db>(db: &'db dyn Db, file: SourceFile, decls: &[Decl]) -> Vec<Source<'db>> {
    decls
        .iter()
        .enumerate()
        .filter(|(_, decl)| decl.group == ImportGroup::Static)
        .filter_map(|(index, decl)| {
            let all = Decl::new(ImportGroup::Static, format!("{}.*", decl.qualifier()));
            let map = map_of(db, file, std::slice::from_ref(&all));
            let owner = map.on_demand.iter().find_map(|star| match star.source {
                vlie_resolve::StarImportSource::Static(owner) => Some(owner),
                _ => None,
            })?;
            Some(Source {
                index,
                decl: decl.clone(),
                supplier: Supplier::new(db, file, &all)?,
                owner,
            })
        })
        .collect()
}

impl<'db> Source<'db> {
    /// Whether a use of `name` that resolves to `symbol` can be one this
    /// import supplies.
    fn supplies(&self, db: &'db dyn Db, name: &str, symbol: &DefKind<'db>) -> bool {
        if !self.decl.is_on_demand() && self.decl.simple() != name {
            return false;
        }
        [Namespace::Value, Namespace::Type].into_iter().any(|ns| {
            self.supplier
                .candidates(db, name, ns)
                .iter()
                .any(|candidate| match (candidate, symbol) {
                    (ResolvedName::Type(found), DefKind::Type(used)) => found == used,
                    (
                        ResolvedName::Member { owner, .. },
                        DefKind::Function(member) | DefKind::Field(member),
                    ) => *owner == member.owner,
                    _ => false,
                })
        })
    }
}

/// The unqualified uses in `file`, each with its name and what it resolves to.
fn uses<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
) -> Vec<(SyntaxToken, SmolStr, Option<DefKind<'db>>)> {
    let index = crate::references::file_references(db, file);
    let mut resolved = rustc_hash::FxHashMap::default();
    for (symbol, ranges) in index.iter() {
        for &(range, kind) in ranges {
            if kind != crate::references::ReferenceKind::Declaration {
                resolved.insert(range, *symbol);
            }
        }
    }
    unqualified_identifiers(root)
        .map(|token| {
            let name = SmolStr::new(vlie_parser::identifier_name(token.text()));
            let symbol = resolved.get(&token.text_range()).copied();
            (token, name, symbol)
        })
        .collect()
}

/// Whether `token`, spelled `name`, is a constant of the enum `owner` in a
/// `case` label of a switch on that enum, which the selector's type resolves
/// without the import and which takes no qualifier before Java 21. Any other
/// `case` expression resolves like the rest of the file.
fn is_enum_label<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
    name: &str,
    owner: TypeId<'db>,
) -> bool {
    let decl = vlie_def::type_decl(db, owner);
    let constant = decl
        .members_by_name(db, &vlie_def::Name::new(name))
        .iter()
        .any(|member| matches!(member.kind, vlie_def::MemberDeclKind::EnumConstant { .. }));
    let in_label = token
        .parent_ancestors()
        .find(|node| {
            matches!(
                node.kind(),
                SyntaxKind::SWITCH_CASE | SyntaxKind::SWITCH_RULE
            )
        })
        .is_some_and(|case| {
            case.children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| matches!(t.kind(), SyntaxKind::COLON | SyntaxKind::ARROW))
                .is_some_and(|end| token.text_range().end() <= end.text_range().start())
        });
    constant && in_label && selector_type(db, file, token) == Some(owner)
}

/// The class of the selector of the switch around `token`.
fn selector_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<TypeId<'db>> {
    let switch = token.parent_ancestors().find(|node| {
        matches!(
            node.kind(),
            SyntaxKind::SWITCH_STMT | SyntaxKind::SWITCH_EXPR
        )
    })?;
    let mut selector = switch.first_child()?;
    while selector.kind() == SyntaxKind::PAREN_EXPR {
        selector = selector.first_child()?;
    }
    let (func, expr) = crate::fixes::lowered_expr_in_file(db, file, &selector)?;
    let inference = vlie_infer::inference(db, func);
    let ty = inference.expr_types.get(expr)?;
    crate::implementation::class_of(db, ty)
}

/// What naming a type at a use reads.
struct Naming<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    root: &'a SyntaxNode,
    block: &'a ImportBlock,
    decls: &'a [Decl],
    uses: &'a [(SyntaxToken, SmolStr, Option<DefKind<'db>>)],
}

impl<'db> Naming<'_, 'db> {
    /// How the use `token` names the type `owner`, whose qualified name is
    /// `fqn`: by its simple name where that reads as this type, importing it
    /// into `add` when the name is free, and in full where that reads so.
    /// `None` when something at the use takes both spellings.
    fn qualifier(
        &self,
        token: &SyntaxToken,
        owner: TypeId<'db>,
        fqn: &str,
        add: &mut Vec<SmolStr>,
    ) -> Option<SmolStr> {
        let (db, file) = (self.db, self.file);
        let simple = fqn.rsplit('.').next().unwrap_or(fqn);
        // Another declaration or use of the name in the file may mean a
        // local, a field or another type.
        let hidden = self
            .uses
            .iter()
            .any(|(_, name, symbol)| name == simple && *symbol != Some(DefKind::Type(owner)));
        if !hidden {
            let mut decls = self.decls.to_vec();
            let path = SmolStr::new(fqn);
            let meant = vlie_resolve::java_file_scope(
                db,
                &map_of(db, file, &decls),
                simple,
                Namespace::Type,
            );
            let import = meant.is_empty()
                && self.block.conflicting(simple, fqn).is_none()
                && !declares_top_level(db, file, simple);
            if import {
                decls.push(Decl::new(ImportGroup::Type, path.clone()));
            }
            let map = map_of(db, file, &decls);
            // A variable obscures a type of its name (JLS 6.4.2).
            if self
                .meaning(&map, token, simple, Namespace::Value)
                .is_empty()
                && self
                    .meaning(&map, token, simple, Namespace::Type)
                    .as_slice()
                    == [ResolvedName::Type(owner)]
            {
                if import && !add.contains(&path) {
                    add.push(path);
                }
                return Some(SmolStr::new(simple));
            }
        }
        // The full name reads as a package path only while nothing at the use
        // is a variable or a type named as its first segment.
        let first = fqn.split('.').next().unwrap_or(fqn);
        let map = map_of(db, file, self.decls);
        let free = [Namespace::Value, Namespace::Type]
            .into_iter()
            .all(|ns| self.meaning(&map, token, first, ns).is_empty())
            && !is_type_parameter(token, first);
        free.then(|| SmolStr::new(fqn))
    }

    /// What `name` means where `token` stands, under the imports of `map`.
    fn meaning(
        &self,
        map: &FileImportMap<'db>,
        token: &SyntaxToken,
        name: &str,
        ns: Namespace,
    ) -> Vec<ResolvedName<'db>> {
        let db = self.db;
        let gap = TextRange::empty(token.text_range().end());
        if let Some(cursor) = crate::cursor_scope::cursor_scope(db, self.file, self.root, gap) {
            return vlie_resolve::resolve_name_in_body(
                db,
                map,
                cursor.func,
                &cursor.body,
                cursor.scope,
                name,
                ns,
                &vlie_resolve::WrittenSupertypes,
            )
            .into_vec();
        }
        // Outside every body, the enclosing classes' members and the imports
        // answer.
        vlie_resolve::resolve_name_in_class(
            db,
            map,
            self.file.file_id(db),
            &enclosing_types(db, self.file, token),
            name,
            ns,
        )
        .into_vec()
    }
}

/// The named classes around `token`, innermost first.
fn enclosing_types<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Vec<TypeId<'db>> {
    let path = crate::navigation::enclosing_class_path(token);
    let package = crate::navigation::file_package(db, file);
    let index = vlie_def::ScopedTypeIndex::new(db, file.file_id(db));
    let mut types: Vec<TypeId<'db>> = Vec::new();
    for name in &path {
        let next = match types.last() {
            Some(&outer) => vlie_def::declared_nested_type_id(db, outer, name),
            None => index.lookup(&package, name).first().copied(),
        };
        let Some(next) = next else {
            break;
        };
        types.push(next);
    }
    types.reverse();
    types
}

/// Whether a type parameter in force at `token` is named `name`.
fn is_type_parameter(token: &SyntaxToken, name: &str) -> bool {
    token.parent_ancestors().any(|node| {
        node.children()
            .filter(|child| child.kind() == SyntaxKind::TYPE_PARAM_LIST)
            .flat_map(|list| list.children())
            .any(|parameter| {
                parameter
                    .descendants_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .find(|t| t.kind() == SyntaxKind::IDENT)
                    .is_some_and(|t| t.text() == name)
            })
    })
}

/// The rewrite the cursor or selection `range` asks for: every name of a
/// static import it touches, or the statically imported name it uses.
fn qualification(db: &dyn Db, file: SourceFile, range: TextRange) -> Option<Qualification> {
    let block = ImportBlock::of(db, file);
    let decls = declarations(&block);
    let at_import = import_at(db, file, range).map(|(_, index)| index);
    let root = root_of(db, file);
    // A cursor anywhere else costs no resolution unless it is on a name.
    let at_name = match at_import {
        Some(index) if decls.get(index)?.group == ImportGroup::Static => None,
        Some(_) => return None,
        None => {
            if !decls.iter().any(|d| d.group == ImportGroup::Static) {
                return None;
            }
            let token = unqualified_identifiers(&root).find(|token| {
                token.text_range().start() <= range.start()
                    && range.end() <= token.text_range().end()
            })?;
            let name = SmolStr::new(vlie_parser::identifier_name(token.text()));
            if !decls
                .iter()
                .any(|d| d.group == ImportGroup::Static && (d.is_on_demand() || d.simple() == name))
            {
                return None;
            }
            Some((token.text_range(), name))
        }
    };
    let sources = static_sources(db, file, &decls);
    let uses = uses(db, file, &root);
    // The imports the request names, and the name it is limited to.
    let (targets, only): (Vec<&Source<'_>>, Option<&SmolStr>) = match &at_name {
        Some((token, name)) => {
            let symbol = uses
                .iter()
                .find(|(t, _, _)| t.text_range() == *token)
                .and_then(|(_, _, symbol)| *symbol)?;
            let targets = sources
                .iter()
                .filter(|s| s.supplies(db, name, &symbol))
                .collect();
            (targets, Some(name))
        }
        None => (
            sources
                .iter()
                .filter(|s| Some(s.index) == at_import)
                .collect(),
            None,
        ),
    };
    let first = targets.first()?;
    let title = match only {
        Some(name) => format!("Qualify the uses of '{name}'"),
        None => format!("Qualify the uses of '{}'", first.decl.path),
    };
    let mut qualified = Vec::new();
    let mut add = Vec::new();
    // The names of each target that some use still needs.
    let mut kept: FxHashSet<usize> = FxHashSet::default();
    for (token, name, symbol) in &uses {
        for source in &targets {
            let wanted = only.is_none_or(|only| only == name);
            let named = source.decl.is_on_demand() || source.decl.simple() == name;
            if !named {
                continue;
            }
            if is_enum_label(db, file, token, name, source.owner) {
                continue;
            }
            match symbol {
                Some(symbol) if source.supplies(db, name, symbol) => {
                    if !wanted {
                        kept.insert(source.index);
                        continue;
                    }
                    let naming = Naming {
                        db,
                        file,
                        root: &root,
                        block: &block,
                        decls: &decls,
                        uses: &uses,
                    };
                    // A use neither spelling reaches refuses the whole rewrite.
                    let prefix =
                        naming.qualifier(token, source.owner, source.decl.qualifier(), &mut add)?;
                    qualified.push((token.text_range(), format_smolstr!("{prefix}.")));
                    break;
                }
                // A use the analysis can't read may need the import.
                None if !source.decl.is_on_demand()
                    || !source
                        .supplier
                        .candidates(db, name, Namespace::Value)
                        .is_empty() =>
                {
                    kept.insert(source.index);
                }
                _ => {}
            }
        }
    }
    if qualified.is_empty() {
        return None;
    }
    let remove = targets
        .iter()
        .map(|s| s.index)
        .filter(|index| !kept.contains(index))
        .collect();
    Some(Qualification {
        block,
        qualified,
        remove,
        add,
        title,
    })
}

impl FixProvider for ExpandStaticImport {
    fn kind(&self) -> ActionKind {
        ActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &FixData) -> SmolStr {
        SmolStr::new_static("expand-static-import")
    }

    fn offer_range(
        &self,
        db: &dyn Db,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, FixData)> {
        let Some(qualification) = qualification(db, file, range) else {
            return Vec::new();
        };
        let data = FixData::ExpandStaticImport {
            start: range.start().into(),
            end: range.end().into(),
        };
        vec![(qualification.title, data)]
    }

    fn compute(
        &self,
        _registry: &[&dyn FixProvider],
        db: &dyn Db,
        file: SourceFile,
        data: &FixData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let &FixData::ExpandStaticImport { start, end } = data else {
            return None;
        };
        Some(rewrite_static(db, file, start, end, options))
    }
}

fn rewrite_static(
    db: &dyn Db,
    file: SourceFile,
    start: u32,
    end: u32,
    options: &FormatOptions,
) -> Result<RefactoringTransaction, TransactionError> {
    let id = file.file_id(db);
    let stale = || TransactionError::StaleContent(id);
    let range = range_of(start, end).ok_or_else(stale)?;
    let qualification = qualification(db, file, range).ok_or_else(stale)?;
    let mut transaction = RefactoringTransaction::new("Qualify static import");
    for (use_range, prefix) in &qualification.qualified {
        transaction.edit(
            db,
            id,
            TextRange::empty(use_range.start()),
            prefix.to_string(),
        )?;
    }
    if let Some((range, insert)) = qualification.block.edit(
        file.content(db),
        &qualification.remove,
        &qualification.add,
        options.imports,
    ) {
        normalized(db, file, &mut transaction, range, insert, options)?;
    }
    transaction.validate(db)
}
