// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Find references (SPC-0290): every place the workspace names a symbol.
//!
//! Each file's references come from what the analysis already resolved:
//! inference's resolution of every call, path, field access and method
//! reference in a body, and the type each type reference and import names.
//! [`file_references`] indexes them by symbol once per file revision. A
//! search reads it only in the files its visibility allows and whose
//! identifiers contain the symbol's name (REQ-7431), so every result is a
//! resolution, never a text match alone (REQ-7433).

use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use smol_str::SmolStr;
use vlie_common::{FileId, SyntaxKind};
use vlie_def::Visibility;
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};

use crate::navigation::{
    def_target, enclosing_class_path, file_package, is_qualified_name, is_type_arguments,
    name_segments, qualified_symbol,
};
use crate::spelling::{NameRole, Spellings, name_token, resolutions};

/// How a reference uses its symbol.
#[derive(
    Copy,
    Clone,
    Debug,
    PartialEq,
    Eq,
    Hash,
    serde::Serialize,
    serde::Deserialize,
    rkyv::Archive,
    rkyv::Serialize,
    rkyv::Deserialize,
)]
pub enum ReferenceKind {
    /// The symbol's own declaration.
    Declaration,
    /// A use that reads the symbol's value or calls it.
    Read,
    /// An assignment to the symbol, or an increment or decrement of it.
    Write,
    /// A type reference that names the symbol.
    TypeRef,
    /// An import that names the symbol.
    Import,
}

/// One place that names a symbol.
#[derive(Clone, Debug, PartialEq, Eq, Hash)]
pub struct Reference {
    /// The file that holds it.
    pub file: FileId,
    /// The name as the file spells it.
    pub range: TextRange,
    /// How it uses the symbol.
    pub kind: ReferenceKind,
}

/// Where a use sits, for ranking by typed context (SPC-0300).
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq, Hash)]
pub struct UsageContext<'db> {
    /// At a member use, the class of the receiver, or the enclosing class
    /// for a use with no receiver.
    pub receiver: Option<TypeId<'db>>,
    /// For a use that fills an argument or a local's initializer, the class
    /// the parameter or the local declares.
    pub expected: Option<TypeId<'db>>,
}

/// The references one file holds, by the symbol they name.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct FileReferences<'db> {
    refs: FxHashMap<DefKind<'db>, Vec<(TextRange, ReferenceKind)>>,
}

/// The context of each use that has one, by the range of its name.
pub(crate) type UsageContexts<'db> = FxHashMap<TextRange, UsageContext<'db>>;

impl<'db> FileReferences<'db> {
    /// The references to `symbol`, in source order.
    pub fn of(&self, symbol: &DefKind<'db>) -> &[(TextRange, ReferenceKind)] {
        self.refs.get(symbol).map_or(&[], Vec::as_slice)
    }

    /// Every symbol the file names, with its references, in no fixed order.
    pub fn iter(&self) -> impl Iterator<Item = (&DefKind<'db>, &[(TextRange, ReferenceKind)])> {
        self.refs
            .iter()
            .map(|(symbol, refs)| (symbol, refs.as_slice()))
    }
}

/// Whether `file` may spell one of `names`, by its word filter, which never
/// omits a name the file spells (REQ-7431).
fn may_spell(db: &dyn Db, file: SourceFile, names: &[SmolStr]) -> bool {
    crate::word_filter::may_spell(db, file, names)
}

/// Keep at most `cap` files' reference indexes.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    file_references::set_lru_capacity(db, cap);
}

/// Every reference in `file`, indexed by the symbol it names. An edit
/// recomputes only the edited file's index.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are foreign types
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing: the `BindingId` of a `DefKind::Local` key of
// `FileReferences::refs`, a `la_arena::Idx<T>`, so `DefKind` cannot derive the
// trait, and the `text_size::TextRange` the map of `FileReferences` holds
// beside `'db` data. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>`
// with no borrow and a `TextRange` is two `u32` offsets; every other key part
// is an interned handle (`TypeId`, `FunctionLoc`, `Name`) or an index, every
// other value a `ReferenceKind`, and the index holds no `rowan` node, token or
// other value tied to a tree.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn file_references<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<FileReferences<'db>> {
    Arc::new(index_file(db, file, None))
}

/// The references of `file` with the context of each use, which only the
/// usage index ranks by (SPC-0300). It isn't memoized: the index keeps its
/// own list, and a request that reads [`file_references`], such as semantic
/// tokens, doesn't pay for the contexts.
pub(crate) fn file_references_with_contexts<'db>(
    db: &'db dyn Db,
    file: SourceFile,
) -> (FileReferences<'db>, UsageContexts<'db>) {
    let mut contexts = UsageContexts::default();
    let references = index_file(db, file, Some(&mut contexts));
    (references, contexts)
}

/// Index `file`'s references, adding each use's context to `contexts` when
/// the caller asks for them.
fn index_file<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    contexts: Option<&mut UsageContexts<'db>>,
) -> FileReferences<'db> {
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let mut found: FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)> = FxHashSet::default();
    body_references(db, file, &root, &mut found, contexts);
    qualified_references(db, file, &root, &mut found);
    let mut refs: FxHashMap<DefKind<'db>, Vec<(TextRange, ReferenceKind)>> = FxHashMap::default();
    for (symbol, range, kind) in found {
        refs.entry(symbol).or_default().push((range, kind));
    }
    for list in refs.values_mut() {
        list.sort_by_key(|(range, _)| range.start());
    }
    FileReferences { refs }
}

/// The class `func` is declared in, for a use with no receiver.
fn enclosing_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    func: vlie_hir::FunctionLoc<'db>,
) -> Option<TypeId<'db>> {
    let tree = vlie_def::queries::item_tree(db, file);
    let fqn = vlie_def::compute_fqn(file.file_id(db), tree, func.item_loc(db)?);
    vlie_def::class_item_for_fqn(tree, &fqn)?;
    Some(TypeId::new(db, DeclOrigin::Source(file.file_id(db)), fqn))
}

/// The class each argument and declared local's initializer of a body is
/// expected to have: the parameter type of the method or constructor the
/// call resolved to, and the inferred type of an initializer whose local
/// declares its type.
fn expected_classes<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    body: &vlie_hir::BodyWithSourceMap<'db>,
    inference: &vlie_hir::InferenceResult<'db>,
) -> FxHashMap<vlie_hir::ExprId<'db>, TypeId<'db>> {
    let mut expected = FxHashMap::default();
    let fim = vlie_resolve::file_import_map(db, file);
    for (id, expr) in body.body.exprs.iter() {
        let (callee, args) = match expr {
            vlie_hir::Expr::Call { args, .. } => {
                (inference.call_resolutions.get(id).copied(), args)
            }
            vlie_hir::Expr::New { args, .. } => {
                (inference.constructor_resolution(id).copied(), args)
            }
            _ => continue,
        };
        let Some(member) = callee.and_then(|def| match def.kind {
            DefKind::Function(m) | DefKind::Constructor(m) => Some(m),
            _ => None,
        }) else {
            continue;
        };
        let Some(params) =
            vlie_infer::member_parameters(db, &fim, member.owner, member.owner, member.index)
        else {
            continue;
        };
        for (i, &arg) in args.iter().enumerate() {
            let ty = params
                .types
                .get(i.min(params.types.len().saturating_sub(1)));
            if let Some(class) = ty.and_then(|&ty| crate::implementation::class_of(db, ty)) {
                expected.insert(arg, class);
            }
        }
    }
    for (_, stmt) in body.body.stmts.iter() {
        if let vlie_hir::Stmt::Let {
            type_ref: Some(_),
            initializer: Some(init),
            ..
        } = stmt
            && let Some(ty) = inference.expr_types.get(*init)
            && let Some(class) = crate::implementation::class_of(db, ty)
        {
            expected.insert(*init, class);
        }
    }
    expected
}

/// The class of the receiver of member use `expr`, or of the enclosing
/// class for one with no receiver.
fn receiver_class<'db>(
    db: &'db dyn Db,
    expr: &vlie_hir::Expr<'db>,
    inference: &vlie_hir::InferenceResult<'db>,
    enclosing: Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    let receiver = match expr {
        vlie_hir::Expr::Call { receiver, .. } | vlie_hir::Expr::MethodRef { receiver, .. } => {
            *receiver
        }
        vlie_hir::Expr::FieldAccess { receiver, .. } => Some(*receiver),
        vlie_hir::Expr::Path(_) => None,
        _ => return None,
    };
    match receiver {
        Some(r) => {
            let ty = inference.expr_types.get(r)?;
            crate::implementation::class_of(db, ty)
        }
        None => enclosing,
    }
}

/// The references inference resolved in the bodies of `file`, with the
/// context of each when `contexts` collects them.
fn body_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    found: &mut FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)>,
    mut contexts: Option<&mut UsageContexts<'db>>,
) {
    // A file names one symbol many times, and listing its spellings reads
    // its declaration, so each symbol's are listed once.
    let mut spellings: FxHashMap<DefKind<'db>, Option<Spellings>> = FxHashMap::default();
    let view = crate::navigation::view_of(db, file);
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let inference = vlie_infer::inference(db, func);
        let of_uses = contexts.is_some().then(|| {
            (
                enclosing_class(db, file, func),
                expected_classes(db, file, &body, &inference),
            )
        });
        for (ptr, &expr) in body.source_map.expr_map.iter() {
            // Lowering maps a short Kotlin template entry to the name
            // inside a token. The range already excludes its dollar prefix.
            if ptr.kind == SyntaxKind::STRING_REF {
                let Some(name) = file
                    .content(db)
                    .get(std::ops::Range::<usize>::from(ptr.range))
                else {
                    continue;
                };
                let name = vlie_parser::identifier_name(name);
                for symbol in resolutions(db, view, &inference, expr) {
                    if spellings_of(db, &mut spellings, symbol)
                        .is_some_and(|spellings| spellings.spells(name))
                    {
                        found.insert((symbol, ptr.range, ReferenceKind::Read));
                    }
                }
                continue;
            }
            let symbols = resolutions(db, view, &inference, expr);
            // Most expressions resolve to nothing and need no node.
            if symbols.is_empty() {
                continue;
            }
            let Some(node) = ptr.to_node(root) else {
                continue;
            };
            for symbol in symbols {
                // A Java call names a Kotlin property by its accessor, and a
                // `new` expression its constructor by its class's name.
                let Some(token) = spellings_of(db, &mut spellings, symbol)
                    .and_then(|spellings| name_token(&node, spellings, NameRole::Use))
                else {
                    continue;
                };
                if let Some(contexts) = contexts.as_deref_mut()
                    && let Some((enclosing, expected)) = &of_uses
                {
                    let is_member = matches!(
                        symbol,
                        DefKind::Function(_) | DefKind::Field(_) | DefKind::Property(_)
                    );
                    let context = UsageContext {
                        receiver: is_member
                            .then(|| {
                                receiver_class(db, &body.body.exprs[expr], &inference, *enclosing)
                            })
                            .flatten(),
                        expected: expected.get(&expr).copied(),
                    };
                    if context != UsageContext::default() {
                        contexts.insert(token.text_range(), context);
                    }
                }
                found.insert((symbol, token.text_range(), access(&node)));
            }
        }
    }
}

/// The spellings of `symbol`, listed on its first use and kept in `known`.
fn spellings_of<'a, 'db>(
    db: &'db dyn Db,
    known: &'a mut FxHashMap<DefKind<'db>, Option<Spellings>>,
    symbol: DefKind<'db>,
) -> Option<&'a Spellings> {
    known
        .entry(symbol)
        .or_insert_with(|| Spellings::of(db, &symbol))
        .as_ref()
}

/// Whether `expr` is written to: the target of an assignment, or the
/// operand of an increment or decrement.
fn access(expr: &SyntaxNode) -> ReferenceKind {
    let Some(parent) = expr.parent() else {
        return ReferenceKind::Read;
    };
    let first_operand = parent.first_child().as_ref() == Some(expr);
    let written = match parent.kind() {
        SyntaxKind::ASSIGN_EXPR | SyntaxKind::KT_ASSIGNMENT_STMT => first_operand,
        SyntaxKind::UNARY_EXPR
        | SyntaxKind::POSTFIX_EXPR
        | SyntaxKind::KT_POSTFIX_EXPR
        | SyntaxKind::KT_UNARY_EXPR => parent
            .children_with_tokens()
            .filter_map(|e| e.into_token())
            .any(|t| matches!(t.text(), "++" | "--")),
        _ => false,
    };
    if written {
        ReferenceKind::Write
    } else {
        ReferenceKind::Read
    }
}

/// The packages and types each qualified name mentions, segment by segment.
fn qualified_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    found: &mut FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)>,
) {
    for reference in root.descendants().filter(|n| is_qualified_name(n.kind())) {
        let nested = reference
            .ancestors()
            .skip(1)
            .take_while(|n| !is_type_arguments(n.kind()))
            .any(|n| is_qualified_name(n.kind()));
        if nested {
            continue;
        }
        let kind = match reference.kind() {
            SyntaxKind::IMPORT_DECL | SyntaxKind::KT_IMPORT_DIRECTIVE => ReferenceKind::Import,
            SyntaxKind::PACKAGE_DECL | SyntaxKind::KT_PACKAGE_DIRECTIVE => {
                ReferenceKind::Declaration
            }
            _ => ReferenceKind::TypeRef,
        };
        let segments = name_segments(&reference);
        let Some(first) = segments.first() else {
            continue;
        };
        let enclosing = enclosing_class_path(first);
        for end in 1..=segments.len() {
            let prefix = &segments[..end];
            if let Some(symbol) = qualified_symbol(db, file, reference.kind(), prefix, &enclosing) {
                found.insert((symbol, prefix[end - 1].text_range(), kind));
            }
        }
    }
}

/// The references to `symbol` across the workspace, and its declaration
/// when `include_declaration` asks for it, in file and then source order.
///
/// A method's references include those to the methods it overrides and to
/// the methods that override it (REQ-8604), because a call through any of
/// them can run it.
pub fn find_references(
    db: &dyn Db,
    symbol: &DefKind<'_>,
    include_declaration: bool,
) -> Vec<Reference> {
    let mut references = Vec::new();
    find_references_by_file(db, symbol, include_declaration, &mut |batch| {
        references.extend_from_slice(batch);
    });
    references
}

/// [`find_references`] one file at a time: `found` takes each file's
/// references, in source order, as soon as that file is read, so a caller
/// can report the first results before the last file is searched. The
/// batches together are [`find_references`]'s answer, in its order.
pub fn find_references_by_file(
    db: &dyn Db,
    symbol: &DefKind<'_>,
    include_declaration: bool,
    found: &mut dyn FnMut(&[Reference]),
) {
    if !crate::semantic(db) {
        return;
    }
    if Spellings::of(db, symbol).is_none() {
        return;
    }
    let declaration = include_declaration
        .then(|| def_target(db, symbol))
        .flatten()
        .map(|target| Reference {
            file: target.file,
            range: target.focus_range,
            kind: ReferenceKind::Declaration,
        });
    // Each member of the family is searched in the files its visibility
    // allows, read from the usage index, which a warm start answers with no
    // inference, or for a local, which has no key, from the file's own
    // references. Each member is spelled its own way: a Kotlin override of
    // a Java getter is read as a property.
    let searches: Vec<_> = override_family(db, symbol)
        .into_iter()
        .map(|member| {
            let key = crate::symbol::index_key(db, &member);
            let names = Spellings::of(db, &member)
                .map(|spellings| spellings.names())
                .unwrap_or_default();
            (member, key, names)
        })
        .collect();
    let mut files: Vec<(FileId, usize)> = searches
        .iter()
        .enumerate()
        .flat_map(|(at, (member, _, _))| {
            candidate_files(db, member)
                .into_iter()
                .map(move |file| (file, at))
        })
        .collect();
    if let Some(declaration) = &declaration {
        files.push((declaration.file, usize::MAX));
    }
    files.sort_unstable();
    files.dedup();
    // Two compilation views of one source file, such as `main`'s and
    // `test`'s, are one file, so a reference both report is kept at its
    // first view only, as `usages::usage_counts` counts it once.
    let mut seen: FxHashSet<(SmolStr, TextRange, ReferenceKind)> = FxHashSet::default();
    let mut batch = Vec::new();
    for group in files.chunk_by(|a, b| a.0 == b.0) {
        let file = group[0].0;
        let Some(source) = db.lookup_file(file) else {
            continue;
        };
        batch.clear();
        batch.extend(declaration.clone().filter(|d| d.file == file));
        for &(_, at) in group {
            let Some((member, key, names)) = searches.get(at) else {
                continue;
            };
            if !may_spell(db, source, names) {
                continue;
            }
            match key {
                Some(key) => {
                    crate::usages::for_key(db, source, key, |range, kind| {
                        batch.push(Reference { file, range, kind });
                    });
                }
                None => {
                    let index = file_references(db, source);
                    batch.extend(
                        index
                            .of(member)
                            .iter()
                            .filter(|(_, kind)| {
                                include_declaration || *kind != ReferenceKind::Declaration
                            })
                            .map(|&(range, kind)| Reference { file, range, kind }),
                    );
                }
            }
        }
        batch.sort_by_key(|r| r.range.start());
        batch.dedup();
        let path = source.path(db);
        batch.retain(|r| seen.insert((path.clone(), r.range, r.kind)));
        if !batch.is_empty() {
            found(&batch);
        }
    }
}

/// The views an override family is read in: each compilation's, where the
/// workspace has compilations, because a library supertype can differ
/// between them, and the pool's first copies.
fn family_views(db: &dyn Db) -> Vec<vlie_def::ClassViewKey<'_>> {
    let mut views = vec![vlie_def::ClassViewKey::POOL];
    if let Some(compilations) = db.file_compilations() {
        for id in compilations.compilations(db).keys() {
            let view = vlie_def::ClassViewKey::of_compilation(db, id.clone());
            if !views.contains(&view) {
                views.push(view);
            }
        }
    }
    views
}

/// `symbol` with every method a call through it can run, for a method: the
/// methods it overrides, the ones that override it, and the siblings that
/// override any method it overrides (REQ-8604, REQ-1337), read in every
/// compilation's view. Any other symbol is its own family.
pub(crate) fn override_family<'db>(db: &'db dyn Db, symbol: &DefKind<'db>) -> Vec<DefKind<'db>> {
    let DefKind::Function(method) = symbol else {
        return vec![*symbol];
    };
    let mut family = vec![*method];
    for view in family_views(db) {
        let roots = crate::implementation::overridden(db, view, *method);
        let below = crate::implementation::overriders(db, view, *method);
        let siblings: Vec<_> = roots
            .iter()
            .flat_map(|&root| crate::implementation::overriders(db, view, root))
            .collect();
        for member in roots.into_iter().chain(below).chain(siblings) {
            if !family.contains(&member) {
                family.push(member);
            }
        }
    }
    family.into_iter().map(DefKind::Function).collect()
}

/// The files that can name `symbol`, as its visibility allows (REQ-1335).
/// Its declaring file is always one, first, because a file outside the
/// workspace, as an editor opens without a workspace root, still names its
/// own declarations, and a rename that missed those uses would be partial
/// (REQ-6047).
fn candidate_files(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<FileId> {
    let mut files = visible_files(db, symbol);
    if let Some(declaring) = declaring_file(db, symbol)
        && !files.contains(&declaring)
    {
        files.insert(0, declaring);
    }
    files
}

/// The source file that declares `symbol`, if source declares it.
fn declaring_file(db: &dyn Db, symbol: &DefKind<'_>) -> Option<FileId> {
    match symbol {
        DefKind::Local { body_owner, .. } => Some(body_owner.file(db)),
        DefKind::Type(tid) => source_file(&tid.origin(db)),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => source_file(&member.owner.origin(db)),
        _ => None,
    }
}

/// The workspace files `symbol`'s visibility lets name it.
fn visible_files(db: &dyn Db, symbol: &DefKind<'_>) -> Vec<FileId> {
    let declaring = match symbol {
        DefKind::Local { body_owner, .. } => return vec![body_owner.file(db)],
        DefKind::Type(tid) => source_file(&tid.origin(db)).map(|f| (f, *tid, None)),
        DefKind::Function(member)
        | DefKind::Field(member)
        | DefKind::Property(member)
        | DefKind::Constructor(member) => {
            source_file(&member.owner.origin(db)).map(|f| (f, member.owner, Some(member.index)))
        }
        _ => None,
    };
    let all = || {
        db.workspace()
            .map(|w| w.files(db).to_vec())
            .unwrap_or_default()
    };
    let Some((file, owner, member)) = declaring else {
        return all();
    };
    let decl = vlie_def::type_decl(db, owner);
    let class_visibility = enclosing_visibility(db, owner);
    let visibility = match member {
        None => class_visibility,
        Some(index) => {
            let Some(found) = decl.member(db, index) else {
                return all();
            };
            // A member is no more visible than its class.
            narrower(found.visibility, class_visibility)
        }
    };
    match visibility {
        Visibility::Private => {
            // A private member is visible in the whole top-level class,
            // which its declaring file holds.
            vec![file]
        }
        Visibility::PackagePrivate => {
            let package = db
                .lookup_file(file)
                .map(|f| file_package(db, f))
                .unwrap_or_default();
            all()
                .into_iter()
                .filter(|&f| {
                    db.lookup_file(f)
                        .is_some_and(|s| file_package(db, s) == package)
                })
                .collect()
        }
        Visibility::Internal => all()
            .into_iter()
            .filter(|&from| {
                vlie_salsa::can_read_internal(db, from, file)
                    || db
                        .module_assignments()
                        .is_none_or(|modules| modules.module_of(db, from).is_none())
            })
            .collect(),
        Visibility::Protected | Visibility::Public => all(),
    }
}

/// The visibility of the class `owner` as code outside it sees it: its own,
/// narrowed by every class it is nested in, because a public member type of
/// a private class is no more visible than that class (REQ-1335).
fn enclosing_visibility(db: &dyn Db, owner: TypeId<'_>) -> Visibility {
    let fqn = owner.fqn(db);
    let mut visibility = vlie_def::type_decl(db, owner).visibility(db);
    for depth in 1..fqn.class_path.len() {
        let outer = vlie_salsa::FqName::new(fqn.package.clone(), fqn.class_path[..depth].into());
        let outer = TypeId::new(db, owner.origin(db), outer);
        visibility = narrower(visibility, vlie_def::type_decl(db, outer).visibility(db));
    }
    visibility
}

fn narrower(a: Visibility, b: Visibility) -> Visibility {
    let rank = |v: Visibility| match v {
        Visibility::Private => 0,
        Visibility::PackagePrivate => 1,
        Visibility::Internal => 2,
        Visibility::Protected => 3,
        Visibility::Public => 4,
    };
    if rank(a) <= rank(b) { a } else { b }
}

fn source_file(origin: &DeclOrigin) -> Option<FileId> {
    match origin {
        DeclOrigin::Source(file) => Some(*file),
        _ => None,
    }
}

#[cfg(test)]
mod tests {
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use super::*;
    use crate::symbol_at;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    /// The references to the symbol at the `nth` match of `needle`, as
    /// `(file, start, kind)`.
    fn refs(
        db: &TestDb,
        file: SourceFile,
        text: &str,
        needle: &str,
        nth: usize,
        declaration: bool,
    ) -> Vec<(FileId, TextSize, ReferenceKind)> {
        let symbol = symbol_at(db.db(), file, at(text, needle, nth)).unwrap();
        find_references(db.db(), &symbol, declaration)
            .into_iter()
            .map(|r| (r.file, r.range.start(), r.kind))
            .collect()
    }

    /// REQ-1334, ADR-0766: a class literal, a qualified constant and enum
    /// constants in annotation element values are references.
    #[test]
    fn names_in_element_values_are_references() {
        let text = crate::navigation::tests::ELEMENT_VALUES;
        let mut db = TestDb::new();
        let file = db
            .add_file_at("q/U.java", text, vlie_salsa::Language::Java)
            .0;
        db.seal_workspace();
        let starts = |needle: &str| -> Vec<TextSize> {
            refs(&db, file, text, needle, 0, false)
                .into_iter()
                .map(|(_, start, _)| start)
                .collect()
        };
        assert_eq!(starts("C {}"), [at(text, "C.class", 0)]);
        assert_eq!(starts("K = 1"), [at(text, "K)", 0), at(text, "K)", 1)]);
        assert_eq!(
            starts("Inner {"),
            [at(text, "Inner.K", 0), at(text, "Inner.K", 1)]
        );
        assert_eq!(
            starts("Outer {"),
            [at(text, "Outer.Inner", 0), at(text, "Outer.Inner", 1)]
        );
        assert_eq!(starts("V, W"), [at(text, "V; }", 0)]);
        assert_eq!(starts("W }"), [at(text, "W)", 0)]);
    }

    #[test]
    fn a_local_is_found_with_its_writes() {
        let text =
            "class A { int f() { int count = 1; count = count + 1; count++; return count; } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        let c = |nth| at(text, "count", nth);
        // From any occurrence, the same set comes back.
        for nth in 0..5 {
            assert_eq!(
                refs(&db, file, text, "count", nth, true),
                [
                    (id, c(0), ReferenceKind::Declaration),
                    (id, c(1), ReferenceKind::Write),
                    (id, c(2), ReferenceKind::Read),
                    (id, c(3), ReferenceKind::Write),
                    (id, c(4), ReferenceKind::Read),
                ],
                "from occurrence {nth}"
            );
        }
        let without = refs(&db, file, text, "count", 0, false);
        assert_eq!(without.len(), 4);
    }

    #[test]
    fn a_method_is_found_at_its_calls_across_files() {
        let lib =
            "package p;\npublic class Lib { public static int twice(int v) { return v * 2; } }";
        let user =
            "package q;\nimport p.Lib;\nclass User { int f() { return Lib.twice(Lib.twice(1)); } }";
        let mut db = TestDb::new();
        let (lib_file, lib_id) = db.add_java(lib);
        let (_, user_id) = db.add_java(user);
        db.seal_workspace();
        assert_eq!(
            refs(&db, lib_file, lib, "twice", 0, true),
            [
                (lib_id, at(lib, "twice", 0), ReferenceKind::Declaration),
                (user_id, at(user, "twice", 0), ReferenceKind::Read),
                (user_id, at(user, "twice", 1), ReferenceKind::Read),
            ]
        );
    }

    #[test]
    fn a_class_is_found_in_types_imports_and_qualifiers() {
        let lib = "package p;\npublic class Box { public static Box make() { return new Box(); } }";
        let user = "package q;\nimport p.Box;\nclass User { Box field; Object f() { Box b = Box.make(); return b; } }";
        let mut db = TestDb::new();
        let (lib_file, lib_id) = db.add_java(lib);
        let (_, user_id) = db.add_java(user);
        db.seal_workspace();
        let found = refs(&db, lib_file, lib, "Box", 0, false);
        let in_user: Vec<_> = found
            .iter()
            .filter(|(f, _, _)| *f == user_id)
            .map(|&(_, start, kind)| (start, kind))
            .collect();
        assert_eq!(
            in_user,
            [
                (at(user, "Box", 0), ReferenceKind::Import),
                (at(user, "Box", 1), ReferenceKind::TypeRef),
                (at(user, "Box", 2), ReferenceKind::TypeRef),
                (at(user, "Box", 3), ReferenceKind::Read),
            ]
        );
        // `Box make()` and `new Box()` in the declaring file.
        assert_eq!(found.iter().filter(|(f, _, _)| *f == lib_id).count(), 2);
    }

    #[test]
    fn a_method_is_found_through_its_overrides() {
        let text = "class Base { void run() {} }\nclass Sub extends Base { void run() {} }\n\
                    class User { void f(Base b, Sub s) { b.run(); s.run(); } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        let calls = [
            (id, at(text, "run", 2), ReferenceKind::Read),
            (id, at(text, "run", 3), ReferenceKind::Read),
        ];
        // From the overridden method and from the override alike.
        assert_eq!(refs(&db, file, text, "run", 0, false), calls);
        assert_eq!(refs(&db, file, text, "run", 1, false), calls);
    }

    #[test]
    fn a_private_member_is_searched_in_its_file_only() {
        let a = "class A { private int secret; int get() { return secret; } }";
        let b = "class B { int secret; int get() { return secret; } }";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_java(a);
        db.add_java(b);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), a_file, at(a, "secret", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &symbol), [a_id]);
        assert_eq!(
            refs(&db, a_file, a, "secret", 1, false),
            [(a_id, at(a, "secret", 1), ReferenceKind::Read)]
        );
    }

    /// REQ-6047: a file outside the workspace, as an editor opens one with
    /// no workspace root, still names its own members, so a rename of one
    /// edits every use, in Java and Kotlin.
    #[test]
    fn a_file_outside_the_workspace_is_searched_for_its_own_members() {
        let java = "class Solo { void f() { g(); } void g() {} }";
        let kotlin = "class Solo { fun f() { g() }\n fun g() {} }";
        for (text, kotlin_file) in [(java, false), (kotlin, true)] {
            let mut db = TestDb::new();
            let (file, id) = if kotlin_file {
                db.add_kotlin(text)
            } else {
                db.add_java(text)
            };
            assert!(db.db().workspace().is_none());
            assert_eq!(
                refs(&db, file, text, "g", 1, true),
                [
                    (id, at(text, "g", 0), ReferenceKind::Read),
                    (id, at(text, "g", 1), ReferenceKind::Declaration),
                ],
                "{text}"
            );
        }
    }

    /// REQ-9905: a Kotlin operator calls a function without spelling its
    /// name, so an operand that spells the name of another declaration is no
    /// reference to that function, and a call that spells it is.
    #[test]
    fn an_operator_is_no_reference_to_a_name_its_operands_spell() {
        let text = "class Money(val n: Int) { operator fun plus(o: Money): Money = o\n\
                    operator fun get(i: Int): Money = this\n\
                    operator fun contains(i: Int): Boolean = true\n\
                    operator fun unaryMinus(): Money = this\n\
                    operator fun invoke(): Money = this }\n\
                    class H(val plus: Money, val get: Int, val contains: Money, \
                    val unaryMinus: Money, val invoke: Money, val v: Money)\n\
                    fun f(a: Money, h: H) { a + h.plus\n a[h.get]\n h.get in h.contains\n\
                    -h.unaryMinus\n h.invoke.n\n\
                    when (1) { in h.contains -> {} }\n\
                    a.plus(a) }\n\
                    fun g(plus: Money, a: Money) { a + plus }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "plus", 0, false),
            [(id, at(text, "plus(a)", 0), ReferenceKind::Read)]
        );
        for name in ["get(i", "contains(i", "unaryMinus()", "invoke()"] {
            assert_eq!(refs(&db, file, text, name, 0, false), [], "{name}");
        }
        // The operand's name still leads to the property it reads.
        assert_eq!(
            refs(&db, file, text, "plus: Money, val", 0, false),
            [(id, at(text, "plus\n", 0), ReferenceKind::Read)]
        );
        assert_eq!(
            definition_at(&db, file, text, "plus }", 0),
            Some(at(text, "plus: Money, a", 0))
        );
    }

    /// REQ-9905: an infix call spells its function between its operands,
    /// and a call of a value spells the value and not its `invoke`.
    #[test]
    fn an_infix_call_names_its_function_and_a_value_call_its_value() {
        let text = "class Money { infix fun of(o: Money): Money = o\n\
                    operator fun invoke(): Money = this }\n\
                    class H(val of: Money, val v: Money, val invoke: H)\n\
                    fun f(a: Money, h: H) { a of h.of\n h.invoke.v() }";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "of(", 0, false),
            [(id, at(text, "of h", 0), ReferenceKind::Read)]
        );
        assert_eq!(refs(&db, file, text, "invoke()", 0, false), []);
    }

    /// REQ-7431: a search reads only the files whose word filter accepts
    /// the name, so a file that never spells it resolves nothing.
    #[test]
    fn a_search_skips_files_whose_filter_rejects_the_name() {
        let lib = "package p;\npublic class Lib { public static int twice(int v) { return v; } }";
        let user = "package q;\nclass User { int f() { return p.Lib.twice(1); } }";
        let other = "package q;\nclass Other { int g() { return 1; } }";
        let mut db = TestDb::new();
        let (lib_file, _) = db.add_java(lib);
        let (user_file, _) = db.add_java(user);
        let (other_file, _) = db.add_java(other);
        db.seal_workspace();
        let names = [SmolStr::new("twice")];
        assert!(may_spell(db.db(), user_file, &names));
        assert!(!may_spell(db.db(), other_file, &names));
        assert_eq!(refs(&db, lib_file, lib, "twice", 0, false).len(), 1);
    }

    /// #757: find references on a constructor finds the `new` expressions
    /// that call it, and not those that call its overload; incoming calls
    /// list the caller.
    #[test]
    fn a_constructor_is_found_at_the_new_expressions_that_call_it() {
        let text = "class P { P(int x) {} P(int x, int y) {} }\nclass A { P f() { return new P(1, 2); } P g() { return new P(3); } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "P(int x, int y)", 0, false),
            [(id, at(text, "P(1, 2)", 0), ReferenceKind::Read)]
        );
        let two = symbol_at(db.db(), file, at(text, "P(int x, int y)", 0)).unwrap();
        let callers: Vec<String> = crate::incoming_calls(db.db(), &two)
            .into_iter()
            .map(|call| call.item.name.to_string())
            .collect();
        assert_eq!(callers, ["f"]);
    }

    /// REQ-9905, ADR-0439: find references on a Kotlin property finds the
    /// Java calls of its accessors, and definition on one leads back to it.
    #[test]
    fn a_kotlin_property_is_found_at_its_java_accessor_calls() {
        let kt = "package p\nclass Box { var size: Int = 0 }";
        let java = "package q;\nimport p.Box;\nclass User { int f(Box b) { b.setSize(2); return b.getSize(); } }";
        let mut db = TestDb::new();
        let (kt_file, _) = db.add_kotlin(kt);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        let found: Vec<_> = refs(&db, kt_file, kt, "size", 0, false)
            .into_iter()
            .filter(|(file, _, _)| *file == java_id)
            .map(|(_, start, _)| start)
            .collect();
        assert_eq!(found, [at(java, "setSize", 0), at(java, "getSize", 0)]);
        let back = crate::definition(db.db(), java_file, at(java, "getSize", 0));
        assert!(
            matches!(&back[..], [crate::Destination::Workspace(t)] if t.focus_range.start() == at(kt, "size", 0)),
            "{back:?}"
        );
    }

    /// REQ-9905, ADR-0439, #759: a Kotlin top-level function is a member of
    /// its file's facade, found at a Kotlin call and at a Java call through
    /// `BoxKt`, and a top-level property at its Java accessor call.
    #[test]
    fn a_kotlin_top_level_declaration_is_found_through_its_facade() {
        let kt =
            "package p\nfun top(): Int = 1\nvar version: String = \"1\"\nfun other(): Int = top()";
        let java = "package q;\nimport p.BoxKt;\nclass User { int f() { BoxKt.setVersion(\"2\"); return BoxKt.top(); } }";
        let mut db = TestDb::new();
        let use_kt = "package p\nfun again(): Int = top() + version.length";
        let (kt_file, kt_id) = db.add_file_at("/w/p/Box.kt", kt, vlie_salsa::Language::Kotlin);
        let (_, use_id) = db.add_file_at("/w/p/Use.kt", use_kt, vlie_salsa::Language::Kotlin);
        let (_, java_id) = db.add_java(java);
        db.seal_workspace();
        let top = refs(&db, kt_file, kt, "top", 0, false);
        let at_top: Vec<_> = top.iter().map(|&(file, start, _)| (file, start)).collect();
        assert!(at_top.contains(&(kt_id, at(kt, "top", 1))), "{top:?}");
        assert!(at_top.contains(&(use_id, at(use_kt, "top", 0))), "{top:?}");
        assert!(at_top.contains(&(java_id, at(java, "top", 0))), "{top:?}");
        let version = refs(&db, kt_file, kt, "version", 0, false);
        assert_eq!(
            version
                .iter()
                .map(|&(file, start, _)| (file, start))
                .collect::<Vec<_>>(),
            [
                (use_id, at(use_kt, "version", 0)),
                (java_id, at(java, "setVersion", 0))
            ]
        );
    }

    /// A short template contributes a read at its name, excluding the dollar.
    #[test]
    fn a_kotlin_short_template_names_the_property() {
        let mut db = TestDb::new();
        let declaration = "package p\nval size = 1";
        let reader = r#"package p
val read = "$size"
val literal = "\$size"
"#;
        let (file, _) = db.add_kotlin(declaration);
        let (_, reader_id) = db.add_kotlin(reader);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), file, at(declaration, "size", 0)).unwrap();
        let references = find_references(db.db(), &symbol, false);
        assert_eq!(references.len(), 1);
        assert_eq!(references[0].file, reader_id);
        assert_eq!(references[0].kind, ReferenceKind::Read);
        assert_eq!(
            references[0].range,
            TextRange::at(at(reader, "size", 0), TextSize::of("size"))
        );
    }

    /// Where definition on the `nth` match of `needle` in `file` leads, as
    /// an offset in a workspace file.
    fn definition_at(
        db: &TestDb,
        file: SourceFile,
        text: &str,
        needle: &str,
        nth: usize,
    ) -> Option<TextSize> {
        match &crate::definition(db.db(), file, at(text, needle, nth))[..] {
            [crate::Destination::Workspace(t)] => Some(t.focus_range.start()),
            _ => None,
        }
    }

    /// REQ-9905: a setter's parameter hides a member in the setter alone.
    #[test]
    fn definition_in_a_getter_skips_the_setter_parameter() {
        let text = "class C(val value: String) {\n  var x: String = \"\"\n    \
                    get() { return value.trim() }\n    set(value) { field = value } }";
        let mut db = TestDb::new();
        let (file, _) = db.add_kotlin(text);
        db.seal_workspace();
        assert_eq!(
            definition_at(&db, file, text, "value.trim", 0),
            Some(at(text, "value: String", 0))
        );
        assert_eq!(
            definition_at(&db, file, text, "value }", 0),
            Some(at(text, "value) {", 0))
        );
    }

    /// ADR-0679: go to definition on a Java call of a Kotlin property's
    /// setter, which kotlinc appends after the class's members, lands on
    /// the property, and hover there shows the property.
    #[test]
    fn definition_on_a_java_setter_call_lands_on_the_kotlin_property() {
        let kt = "package p\nclass Box {\n  fun clear() {}\n  var size: Int = 0\n}";
        let java =
            "package q;\nimport p.Box;\nclass User { void f(Box b) { b.setSize(2); b.clear(); } }";
        let mut db = TestDb::new();
        db.add_kotlin(kt);
        let (java_file, _) = db.add_java(java);
        db.seal_workspace();
        assert_eq!(
            definition_at(&db, java_file, java, "setSize", 0),
            Some(at(kt, "size", 0))
        );
        assert_eq!(
            definition_at(&db, java_file, java, "clear", 0),
            Some(at(kt, "clear", 0))
        );
        let hover = crate::hover(db.db(), java_file, at(java, "setSize", 0)).unwrap();
        assert!(
            hover.markdown.contains("var size: Int"),
            "{}",
            hover.markdown
        );
    }

    /// ADR-0679: what a companion object and an object put on the JVM, a
    /// static field, a static copy of a `@JvmStatic` function and the
    /// `INSTANCE` field, leads from Java to the Kotlin declaration, and find
    /// references on the Kotlin declaration counts the Java use.
    #[test]
    fn kotlin_static_members_lead_from_java_to_their_declarations() {
        let kt = "package p\nclass Outer {\n  companion object {\n    @JvmField val NAME = \"n\"\n    \
                  @JvmStatic fun make(): Int = 1\n  }\n}\nobject Reg { fun ping(): Int = 1 }";
        let java = "package q;\nimport p.Outer;\nimport p.Reg;\n\
                    class User { Object f() { Reg.INSTANCE.ping(); Outer.make(); return Outer.NAME; } }";
        let mut db = TestDb::new();
        let (kt_file, _) = db.add_kotlin(kt);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        assert_eq!(
            definition_at(&db, java_file, java, "NAME", 0),
            Some(at(kt, "NAME", 0))
        );
        assert_eq!(
            definition_at(&db, java_file, java, "make", 0),
            Some(at(kt, "make", 0))
        );
        assert_eq!(
            definition_at(&db, java_file, java, "INSTANCE", 0),
            Some(at(kt, "Reg", 0))
        );
        let make = refs(&db, kt_file, kt, "make", 0, false);
        assert!(
            make.contains(&(java_id, at(java, "make", 0), ReferenceKind::Read)),
            "{make:?}"
        );
        let name = refs(&db, kt_file, kt, "NAME", 0, false);
        assert!(
            name.contains(&(java_id, at(java, "NAME", 0), ReferenceKind::Read)),
            "{name:?}"
        );
    }

    /// ADR-0679: a Kotlin top-level function `@JvmName` renames for Java is
    /// one symbol under both names: definition on the Java call lands on it,
    /// and find references counts the Java call and the Kotlin one.
    #[test]
    fn a_renamed_top_level_function_is_one_symbol_in_both_languages() {
        let kt = "package p\n@JvmName(\"topIt\")\nfun top(): Int = 1\nfun other(): Int = top()";
        let java = "package q;\nclass User { int f() { return p.BoxKt.topIt(); } }";
        let mut db = TestDb::new();
        let (kt_file, kt_id) = db.add_file_at("/w/p/Box.kt", kt, vlie_salsa::Language::Kotlin);
        let (java_file, java_id) = db.add_java(java);
        db.seal_workspace();
        // `top(): Int` is the declaration, past the `@JvmName` that spells
        // `topIt`.
        assert_eq!(
            definition_at(&db, java_file, java, "topIt", 0),
            Some(at(kt, "top(): Int", 0))
        );
        let found: Vec<_> = refs(&db, kt_file, kt, "top(): Int", 0, false)
            .into_iter()
            .map(|(file, start, _)| (file, start))
            .collect();
        assert!(
            found.contains(&(java_id, at(java, "topIt", 0))),
            "{found:?}"
        );
        assert!(found.contains(&(kt_id, at(kt, "top()", 1))), "{found:?}");
    }

    /// ADR-0679: Java sees the parts of a `@JvmMultifileClass` facade as one
    /// class, so a call of a function another part declares resolves, and
    /// definition on it lands in that part's file.
    #[test]
    fn a_java_call_reaches_every_part_of_a_multifile_facade() {
        let head = "@file:JvmName(\"Util\")\n@file:JvmMultifileClass\npackage p\n";
        let a = format!("{head}fun first(): Int = 1");
        let b = format!("{head}fun second(): Int = 2");
        let java =
            "package q;\nclass User { int f() { return p.Util.first() + p.Util.second(); } }";
        let mut db = TestDb::new();
        let (_, a_id) = db.add_file_at("/w/p/A.kt", &a, vlie_salsa::Language::Kotlin);
        let (_, b_id) = db.add_file_at("/w/p/B.kt", &b, vlie_salsa::Language::Kotlin);
        let (java_file, _) = db.add_java(java);
        db.seal_workspace();
        for (name, file, text) in [("first", a_id, &a), ("second", b_id, &b)] {
            let found = crate::definition(db.db(), java_file, at(java, name, 0));
            assert!(
                matches!(&found[..], [crate::Destination::Workspace(t)]
                    if t.file == file && t.focus_range.start() == at(text, name, 0)),
                "{name}: {found:?}"
            );
        }
    }

    /// REQ-9905: a Kotlin property is searched under the accessor names Java
    /// calls it by.
    #[test]
    fn a_kotlin_property_is_searched_by_its_jvm_names() {
        let text = "package p\nclass Box { var size: Int = 0 }";
        let (db, file) = TestDb::single_kotlin(text);
        let symbol = symbol_at(db.db(), file, at(text, "size", 0)).unwrap();
        let names = Spellings::of(db.db(), &symbol).unwrap().names();
        assert_eq!(names, ["size", "getSize", "setSize"].map(SmolStr::new));
    }

    #[test]
    fn package_segments_agree_across_declarations_imports_and_qualified_types() {
        let lib = "package demo.api; public class Box {}";
        let user = "package other\nimport demo.api.Box\nclass User(val item: demo.api.Box)";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(lib);
        let (source, other) = db.add_kotlin(user);
        db.seal_workspace();
        assert!(matches!(
            symbol_at(db.db(), source, at(user, "Box", 0)),
            Some(DefKind::Type(_))
        ));
        for name in ["demo", "api"] {
            let references = refs(&db, file, lib, name, 0, false);
            assert_eq!(
                references,
                [
                    (other, at(user, name, 0), ReferenceKind::Import),
                    (other, at(user, name, 1), ReferenceKind::TypeRef),
                ]
            );
            let all = refs(&db, file, lib, name, 0, true);
            assert_eq!(all.len(), 3);
            assert!(all.contains(&(id, at(lib, name, 0), ReferenceKind::Declaration)));
        }
    }

    /// REQ-8604, REQ-1337: a call through a sibling override, one that
    /// overrides the same method, can run the method, so it is found from
    /// an override that isn't the root.
    #[test]
    fn a_method_is_found_through_its_sibling_overrides() {
        let text = "class Base { void run() {} }\nclass A extends Base { void run() {} }\n\
                    class B extends Base { void run() {} }\n\
                    class User { void f(B b) { b.run(); } }";
        let mut db = TestDb::new();
        let (file, id) = db.add_java(text);
        db.seal_workspace();
        assert_eq!(
            refs(&db, file, text, "run", 1, false),
            [(id, at(text, "run", 3), ReferenceKind::Read)]
        );
    }

    /// Two compilation views of one source file report a reference once.
    #[test]
    fn a_reference_two_views_report_is_found_once() {
        let lib = "package p;\npublic class Lib { public static void go() {} }";
        let user = "package q;\nclass User { void f() { p.Lib.go(); } }";
        let mut db = TestDb::new();
        let (lib_file, _) = db.add_file_at("/w/src/p/Lib.java", lib, vlie_salsa::Language::Java);
        let (_, main) = db.add_file_at("/w/src/q/User.java", user, vlie_salsa::Language::Java);
        db.add_file_at("/w/src/q/User.java", user, vlie_salsa::Language::Java);
        db.seal_workspace();
        let found = refs(&db, lib_file, lib, "go", 0, false);
        assert_eq!(found, [(main, at(user, "go", 0), ReferenceKind::Read)]);
    }

    /// REQ-1335: a public member of a private nested class is searched in
    /// the nested class's file only, because no other file can name it.
    #[test]
    fn a_member_of_a_private_nested_class_is_searched_in_its_file() {
        let a = "class A { private static class Inner { public void go() {} } }";
        let b = "class B { void go() {} }";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_java(a);
        db.add_java(b);
        db.seal_workspace();
        let symbol = symbol_at(db.db(), a_file, at(a, "go", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &symbol), [a_id]);
    }

    /// A Kotlin `internal` declaration is searched in its own module's
    /// files only.
    #[test]
    fn an_internal_declaration_is_searched_in_its_module() {
        use std::collections::BTreeMap;

        let a = "package p\ninternal fun helper() {}";
        let b = "package p\nfun user() { helper() }";
        let c = "package p\nfun other() {}";
        let mut db = TestDb::new();
        let (a_file, a_id) = db.add_kotlin(a);
        let (_, b_id) = db.add_kotlin(b);
        let (_, c_id) = db.add_kotlin(c);
        let (_, loose) = db.add_kotlin("package p\nfun loose() { helper() }");
        db.seal_workspace();
        let by_file = BTreeMap::from([
            (a_id, SmolStr::new("core")),
            (b_id, SmolStr::new("core")),
            (c_id, SmolStr::new("app")),
        ]);
        let modules = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
        db.db_mut().set_module_assignments(modules);
        let symbol = symbol_at(db.db(), a_file, at(a, "helper", 0)).unwrap();
        assert_eq!(candidate_files(db.db(), &symbol), [a_id, b_id, loose]);
    }
}
