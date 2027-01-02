// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The `refactor.rewrite` actions that spell out a Java import (SPC-0370):
//! an on-demand import becomes the single imports the file uses from it, and
//! a statically imported member's uses become qualified references.

use rowan::TextRange;
use rustc_hash::FxHashSet;
use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_hir_queries::DefKind;
use vlie_name_resolution::{FileImportMap, Namespace, ResolvedName};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, SourceFile, TypeId, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use super::resolution::{
    Decl, Supplier, declarations, looked_up_names, map_of, root_of, same_meaning,
    unqualified_identifiers, used_names,
};
use super::{ImportBlock, ImportGroup, declares_top_level};
use crate::cursor_scope::NamePlace;
use crate::fixes::{CodeActionData, CodeActionKind, CodeActionProvider};
use crate::formatting::FormatOptions;
use crate::transaction::{RefactoringTransaction, TransactionError};

/// The index of the import of `block` that holds `range`.
fn import_at(block: &ImportBlock, range: TextRange) -> Option<usize> {
    block
        .imports()
        .iter()
        .position(|import| import.statement.contains_range(range))
}

/// Replaces one on-demand import with what the file uses from it.
pub struct ExpandOnDemandImport;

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
    let block = ImportBlock::of(db, file);
    let index = import_at(&block, range)?;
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
    let group = wildcard.group;
    let singles: Vec<SmolStr> = supplied
        .iter()
        .map(|name| format_smolstr!("{owner}.{name}"))
        .filter(|path| {
            !decls
                .iter()
                .enumerate()
                .any(|(i, decl)| i != index && decl.group == group && decl.path == *path)
        })
        .collect();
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

impl CodeActionProvider for ExpandOnDemandImport {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("expand-on-demand-import")
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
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
        let data = CodeActionData::ExpandOnDemandImport {
            start: import.statement.start().into(),
            end: import.statement.end().into(),
        };
        vec![(title, data)]
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let &CodeActionData::ExpandOnDemandImport { start, end } = data else {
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
pub struct ExpandStaticImport;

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
                vlie_name_resolution::StarImportSource::Static(owner) => Some(owner),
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

/// An unqualified use, with its name and what it resolves to.
type Use<'db> = (SyntaxToken, SmolStr, Option<DefKind<'db>>);

/// The unqualified uses in `file`.
fn uses<'db>(db: &'db dyn Db, file: SourceFile, root: &SyntaxNode) -> Vec<Use<'db>> {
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
            let name = SmolStr::new(vlie_parse_queries::identifier_name(token.text()));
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
    let decl = vlie_declaration_index::type_decl(db, owner);
    let constant = decl
        .members_by_name(db, &vlie_item_tree::Name::new(name))
        .iter()
        .any(|member| {
            matches!(
                member.kind,
                vlie_declaration_types::MemberDeclKind::EnumConstant
            )
        });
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
    let inference = vlie_inference_bodies::inference(db, func);
    let ty = inference.expr_types.get(expr)?;
    crate::implementation::class_of(db, ty)
}

/// How the uses of one static import can name the type it reads from.
struct Owner<'db> {
    id: TypeId<'db>,
    /// The qualified name.
    path: SmolStr,
    simple: SimpleName<'db>,
}

/// Whether a type goes by its simple name in the file.
enum SimpleName<'db> {
    /// Another declaration or use of the name in the file may mean a local, a
    /// field or another type.
    Hidden,
    /// The name has a meaning in the file's scope already, or can't be
    /// imported.
    InScope,
    /// The name is free, and the file's import map once it is imported.
    Importable(Box<FileImportMap<'db>>),
}

/// What naming a type at a use reads.
struct Naming<'a, 'db> {
    db: &'db dyn Db,
    file: SourceFile,
    root: &'a SyntaxNode,
    /// The file's import map.
    map: FileImportMap<'db>,
}

impl<'db> Naming<'_, 'db> {
    /// How the type that `source` reads from goes by its name among `uses` and
    /// the imports of `block`, which are `decls`.
    fn owner(
        &self,
        source: &Source<'db>,
        block: &ImportBlock,
        decls: &[Decl],
        uses: &[Use<'db>],
    ) -> Owner<'db> {
        let (db, file) = (self.db, self.file);
        let id = source.owner;
        let path = SmolStr::new(source.decl.qualifier());
        let name = simple_name(&path);
        let hidden = uses
            .iter()
            .any(|(_, used, symbol)| used == name && *symbol != Some(DefKind::Type(id)));
        let simple = if hidden {
            SimpleName::Hidden
        } else if vlie_name_resolution::java_file_scope(db, &self.map, name, Namespace::Type)
            .is_empty()
            && block.conflicting(name, &path).is_none()
            && !declares_top_level(db, file, name)
        {
            let mut decls = decls.to_vec();
            decls.push(Decl::new(ImportGroup::Type, path.clone()));
            SimpleName::Importable(Box::new(map_of(db, file, &decls)))
        } else {
            SimpleName::InScope
        };
        Owner { id, path, simple }
    }

    /// How the use `token` names the type `owner`: by its simple name where
    /// that reads as this type, importing it into `add` when the name is free,
    /// and in full where that reads so. `None` when something at the use takes
    /// both spellings.
    fn qualifier(
        &self,
        token: &SyntaxToken,
        owner: &Owner<'db>,
        add: &mut Vec<SmolStr>,
    ) -> Option<SmolStr> {
        let place = |map| NamePlace {
            db: self.db,
            file: self.file,
            map,
            root: self.root,
            token,
        };
        let map = match &owner.simple {
            SimpleName::Hidden => None,
            SimpleName::InScope => Some(&self.map),
            SimpleName::Importable(map) => Some(map.as_ref()),
        };
        let simple = simple_name(&owner.path);
        let reads_as_owner = map.is_some_and(|map| place(map).names_type(simple, owner.id));
        if reads_as_owner {
            if matches!(owner.simple, SimpleName::Importable(_)) && !add.contains(&owner.path) {
                add.push(owner.path.clone());
            }
            return Some(SmolStr::new(simple));
        }
        let first = owner.path.split('.').next().unwrap_or(&owner.path);
        place(&self.map)
            .names_package(first, false)
            .then(|| owner.path.clone())
    }
}

/// The last name of the dotted `path`.
fn simple_name(path: &str) -> &str {
    path.rsplit('.').next().unwrap_or(path)
}

/// What a cursor or selection asks to qualify.
enum Request {
    /// Every use of the static import at this index.
    Import(usize),
    /// Every use of the statically imported name that is used here.
    Name(TextRange, SmolStr),
}

/// What `range` asks of the file's imports `decls`. A cursor on no import and
/// no name one can bring in costs no resolution.
fn request(
    block: &ImportBlock,
    decls: &[Decl],
    root: &SyntaxNode,
    range: TextRange,
) -> Option<Request> {
    let is_static = |decl: &Decl| decl.group == ImportGroup::Static;
    if let Some(index) = import_at(block, range) {
        return is_static(decls.get(index)?).then_some(Request::Import(index));
    }
    if !decls.iter().any(is_static) {
        return None;
    }
    let token = unqualified_identifiers(root).find(|t| t.text_range().contains_range(range))?;
    let name = SmolStr::new(vlie_parse_queries::identifier_name(token.text()));
    decls
        .iter()
        .any(|d| is_static(d) && (d.is_on_demand() || d.simple() == name))
        .then(|| Request::Name(token.text_range(), name))
}

/// The rewrite the cursor or selection `range` asks for: every name of a
/// static import it touches, or the statically imported name it uses.
fn qualification(db: &dyn Db, file: SourceFile, range: TextRange) -> Option<Qualification> {
    let block = ImportBlock::of(db, file);
    let decls = declarations(&block);
    let root = root_of(db, file);
    let request = request(&block, &decls, &root, range)?;
    let sources = static_sources(db, file, &decls);
    let uses = uses(db, file, &root);
    // The imports the request names, and the name it is limited to.
    let (targets, only): (Vec<&Source<'_>>, Option<&SmolStr>) = match &request {
        Request::Name(token, name) => {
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
        Request::Import(index) => (sources.iter().filter(|s| s.index == *index).collect(), None),
    };
    let first = targets.first()?;
    let title = match only {
        Some(name) => format!("Qualify the uses of '{name}'"),
        None => format!("Qualify the uses of '{}'", first.decl.path),
    };
    let naming = Naming {
        db,
        file,
        root: &root,
        map: map_of(db, file, &decls),
    };
    let targets: Vec<(&Source<'_>, Owner<'_>)> = targets
        .into_iter()
        .map(|source| (source, naming.owner(source, &block, &decls, &uses)))
        .collect();
    let mut qualified = Vec::new();
    let mut add = Vec::new();
    // The names of each target that some use still needs.
    let mut kept: FxHashSet<usize> = FxHashSet::default();
    for (token, name, symbol) in &uses {
        for (source, owner) in &targets {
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
                    // A use neither spelling reaches refuses the whole rewrite.
                    let prefix = naming.qualifier(token, owner, &mut add)?;
                    qualified.push((token.text_range(), format_smolstr!("{prefix}.")));
                    break;
                }
                // A use the analysis can't read may need the import.
                None if !source.decl.is_on_demand()
                    || source.supplier.supplies(db, &naming.map, name) =>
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
        .map(|(source, _)| source.index)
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

impl CodeActionProvider for ExpandStaticImport {
    fn kind(&self) -> CodeActionKind {
        CodeActionKind::Rewrite
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn id(&self, _: &CodeActionData) -> SmolStr {
        SmolStr::new_static("expand-static-import")
    }

    fn offer_range(
        &self,
        db: &VlieDatabase,
        file: SourceFile,
        range: TextRange,
    ) -> Vec<(String, CodeActionData)> {
        let Some(qualification) = qualification(db, file, range) else {
            return Vec::new();
        };
        let data = CodeActionData::ExpandStaticImport {
            start: range.start().into(),
            end: range.end().into(),
        };
        vec![(qualification.title, data)]
    }

    fn compute(
        &self,
        _registry: &[&dyn CodeActionProvider],
        db: &VlieDatabase,
        file: SourceFile,
        data: &CodeActionData,
        options: &FormatOptions,
    ) -> Option<Result<RefactoringTransaction, TransactionError>> {
        let &CodeActionData::ExpandStaticImport { start, end } = data else {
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
