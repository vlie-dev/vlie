// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference index of one file (SPC-0290): what inference and type
//! resolution say each of its names denotes.

use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::DefKind;
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;
use vlie_type_model::Nullability;

use vlie_analysis_symbols::navigation::{
    annotation_name, directive_type_names, enclosing_class_path, imported_callables, in_annotation,
    is_qualified_name, is_type_arguments, name_of, name_segments, qualified_symbol,
};
use vlie_analysis_symbols::spelling::{
    Spellings, UseToken, convention_resolutions, naming_expr, operator_resolutions, operator_use,
    resolutions, use_token,
};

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
    /// A Kotlin operator that calls the symbol, a function, by convention
    /// and spells no name: the `+` of `a + b` for `plus`. An edit of the
    /// name has no text to change there.
    Operator,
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

/// How the value a Kotlin name reads, or a call it names returns, may be
/// null.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum ValueNullness {
    /// The value's type is nullable.
    Nullable,
    /// The value has a platform type: a Java declaration that states no
    /// nullness gives it.
    Platform,
}

/// The references one file holds, by the symbol they name.
#[derive(Clone, PartialEq, Eq, Default)]
pub struct FileReferences<'db> {
    refs: FxHashMap<DefKind<'db>, Vec<(TextRange, ReferenceKind)>>,
    // A documentation link has a range in a comment rather than an expression.
    documentation: FxHashMap<DefKind<'db>, Vec<TextRange>>,
    /// The names a smart cast narrows where they stand.
    smart_casts: FxHashSet<TextRange>,
    /// The Kotlin callees that name the property of a Java getter whose
    /// value the call takes, `callback` in `r.callback(1)`.
    property_callees: FxHashSet<TextRange>,
    /// The Kotlin names whose value may be null.
    nullness: FxHashMap<TextRange, ValueNullness>,
}

/// The context of each use that has one, by the range of its name.
pub type UsageContexts<'db> = FxHashMap<TextRange, UsageContext<'db>>;

impl<'db> FileReferences<'db> {
    /// The code references to `symbol`, in source order.
    pub fn of(&self, symbol: &DefKind<'db>) -> &[(TextRange, ReferenceKind)] {
        self.refs.get(symbol).map_or(&[], Vec::as_slice)
    }

    /// Whether this file names the symbol, in code or in documentation.
    pub fn mentions(&self, symbol: &DefKind<'db>) -> bool {
        self.refs.contains_key(symbol) || self.documentation.contains_key(symbol)
    }

    /// The symbols this file names, including symbols named solely in documentation.
    pub fn symbols(&self) -> impl Iterator<Item = &DefKind<'db>> {
        self.refs.keys().chain(
            self.documentation
                .keys()
                .filter(|symbol| !self.refs.contains_key(*symbol)),
        )
    }

    /// The documentation links in this file that resolve to `symbol`, in source order.
    pub fn documentation_of(&self, symbol: &DefKind<'db>) -> &[TextRange] {
        self.documentation.get(symbol).map_or(&[], Vec::as_slice)
    }

    /// The symbols named in documentation and the ranges that refer to them.
    pub fn documentation(&self) -> impl Iterator<Item = (&DefKind<'db>, &[TextRange])> {
        self.documentation
            .iter()
            .map(|(symbol, ranges)| (symbol, ranges.as_slice()))
    }

    /// The names a smart cast narrows where they stand, the implicit `it`
    /// included, which names no symbol.
    pub fn smart_casts(&self) -> impl Iterator<Item = TextRange> + '_ {
        self.smart_casts.iter().copied()
    }

    /// Whether the name that spans `range` is a callee that names the
    /// property of a Java getter, whose value the call takes, and not the
    /// getter. `j.isCallback(1)` and `j.isCallback()` spell the two alike.
    pub fn is_property_callee(&self, range: TextRange) -> bool {
        self.property_callees.contains(&range)
    }

    /// The Kotlin names, by range, whose value may be null where they stand,
    /// after smart casts.
    pub fn nullness(&self) -> impl Iterator<Item = (TextRange, ValueNullness)> + '_ {
        self.nullness.iter().map(|(&range, &value)| (range, value))
    }

    /// Every symbol the file names in code, with its references, in no fixed order.
    pub fn iter(&self) -> impl Iterator<Item = (&DefKind<'db>, &[(TextRange, ReferenceKind)])> {
        self.refs
            .iter()
            .map(|(symbol, refs)| (symbol, refs.as_slice()))
    }
}

/// Keep at most `cap` files' reference indexes.
pub fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    file_references::set_lru_capacity(db, cap);
}

/// The site of the name `token` of `file`. Syntax tells a callee, and
/// inference whether it names a method or the property whose value the call
/// takes, which `isCallback` in `j.isCallback(1)` spells alike.
pub fn use_site(
    db: &dyn Db,
    file: SourceFile,
    token: &vlie_parse_queries::SyntaxToken,
) -> vlie_analysis_symbols::spelling::UseSite {
    match vlie_analysis_symbols::spelling::UseSite::of(token, file.language(db)) {
        vlie_analysis_symbols::spelling::UseSite::Kotlin
            if file_references(db, file).is_property_callee(token.text_range()) =>
        {
            vlie_analysis_symbols::spelling::UseSite::KotlinProperty
        }
        site => site,
    }
}

/// Resolved uses in `file`, indexed by declared-view symbol identity. The
/// query reads the file's syntax and resolution results, so an edit to
/// a declaration revalidates the files whose uses depend on it.
// SAFETY: `unsafe(non_salsa_values)` suppresses the generated `SalsaValue`
// retention check for this query's output. The blockers are foreign types
// Salsa does not implement the trait for, which the orphan rule keeps this
// crate from doing: the `BindingId` of a `DefKind::Local` key of
// `FileReferences::refs`, a `la_arena::Idx<T>`, so `DefKind` cannot derive the
// trait, and the `text_size::TextRange` the map and sets of `FileReferences`
// hold beside `'db` data, as is the `ValueNullness` of the nullness map, a
// fieldless enum. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>`
// with no borrow and a `TextRange` is two `u32` offsets; every other key part
// is an interned handle (`TypeId`, `FunctionLoc`, `Name`) or an index, every
// other value a `ReferenceKind` or documentation range. The index holds no
// `rowan` node, token or other value tied to a tree.
#[salsa::tracked(lru = 128, returns(clone), unsafe(non_salsa_values))]
pub fn file_references<'db>(db: &'db dyn Db, file: SourceFile) -> Arc<FileReferences<'db>> {
    Arc::new(index_file(db, file, None))
}

/// The references of `file` with the context of each use, which only the
/// usage index ranks by (SPC-0300). It isn't memoized: the index keeps its
/// own list, and a request that reads [`file_references`], such as semantic
/// tokens, doesn't pay for the contexts.
pub fn file_references_with_contexts<'db>(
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
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let mut found: FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)> = FxHashSet::default();
    let mut index = FileReferences::default();
    body_references(db, file, &root, &mut found, &mut index, contexts);
    qualified_references(db, file, &root, &mut found);
    annotation_references(db, file, &root, &mut found);
    documentation_references(db, file, &root, &mut index);
    for (symbol, range, kind) in found {
        index.refs.entry(symbol).or_default().push((range, kind));
    }
    for list in index.refs.values_mut() {
        sort_references(list);
    }
    index
}

fn sort_references(list: &mut [(TextRange, ReferenceKind)]) {
    list.sort_by_key(|&(range, kind)| (range.start(), range.end(), kind as u8));
}

/// The class `func` is declared in, for a use with no receiver.
fn enclosing_class<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    func: vlie_hir_queries::FunctionLoc<'db>,
) -> Option<TypeId<'db>> {
    let tree = vlie_item_tree::queries::item_tree(db, file);
    let fqn = vlie_declaration_index::compute_fqn(file.file_id(db), tree, func.item_loc(db)?);
    vlie_declaration_index::class_item_for_fqn(tree, &fqn)?;
    Some(TypeId::new(db, DeclOrigin::Source(file.file_id(db)), fqn))
}

/// The class each argument and declared local's initializer of a body is
/// expected to have: the parameter type of the method or constructor the
/// call resolved to, and the inferred type of an initializer whose local
/// declares its type.
fn expected_classes<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    body: &vlie_hir_queries::BodyWithSourceMap<'db>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
) -> FxHashMap<vlie_hir_queries::ExprId<'db>, TypeId<'db>> {
    let mut expected = FxHashMap::default();
    let fim = vlie_name_resolution::file_import_map(db, file);
    for (id, expr) in body.body.exprs.iter() {
        let (callee, args) = match expr {
            vlie_hir_queries::Expr::Call { args, .. } => {
                (inference.call_resolutions.get(id).copied(), args)
            }
            vlie_hir_queries::Expr::New { args, .. } => {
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
            vlie_inference_bodies::member_parameters(db, &fim, member.owner, member.owner, member.index)
        else {
            continue;
        };
        for (i, &arg) in args.iter().enumerate() {
            let ty = params
                .types
                .get(i.min(params.types.len().saturating_sub(1)));
            if let Some(class) = ty.and_then(|&ty| vlie_analysis_symbols::reference_types::class_of(db, ty)) {
                expected.insert(arg, class);
            }
        }
    }
    for (_, stmt) in body.body.stmts.iter() {
        if let vlie_hir_queries::Stmt::Let {
            type_ref: Some(_),
            initializer: Some(init),
            ..
        } = stmt
            && let Some(ty) = inference.expr_types.get(*init)
            && let Some(class) = vlie_analysis_symbols::reference_types::class_of(db, ty)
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
    expr: &vlie_hir_queries::Expr<'db>,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    enclosing: Option<TypeId<'db>>,
) -> Option<TypeId<'db>> {
    let receiver = match expr {
        vlie_hir_queries::Expr::Call { receiver, .. } | vlie_hir_queries::Expr::MethodRef { receiver, .. } => {
            *receiver
        }
        vlie_hir_queries::Expr::FieldAccess { receiver, .. } => Some(*receiver),
        vlie_hir_queries::Expr::Path(_) => None,
        _ => return None,
    };
    match receiver {
        Some(r) => {
            let ty = inference.expr_types.get(r)?;
            vlie_analysis_symbols::reference_types::class_of(db, ty)
        }
        None => enclosing,
    }
}

#[cfg(any(test, feature = "reference-test-probes"))]
thread_local! {
    /// The bodies this thread has read usage contexts from.
    pub static CONTEXT_BODIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
}

/// The references inference resolved in the bodies of `file`, in `index` the
/// names smart casts narrow and the callees that name a Java property, and
/// the context of each use when `contexts` collects them.
fn body_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    found: &mut FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)>,
    index: &mut FileReferences<'db>,
    mut contexts: Option<&mut UsageContexts<'db>>,
) {
    // A file names one symbol many times, and listing its spellings reads
    // its declaration, so each symbol's are listed once.
    let mut spellings: FxHashMap<DefKind<'db>, Option<Spellings>> = FxHashMap::default();
    let view = vlie_analysis_symbols::navigation::view_of(db, file);
    // Java's types state no nullness, so only Kotlin reads one from them.
    let kotlin = file.language(db).is_kotlin();
    for func in vlie_analysis_symbols::navigation::file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let inference = vlie_inference_bodies::inference(db, func);
        let of_uses = contexts.is_some().then(|| {
            #[cfg(any(test, feature = "reference-test-probes"))]
            CONTEXT_BODIES.set(CONTEXT_BODIES.get() + 1);
            (
                enclosing_class(db, file, func),
                expected_classes(db, file, &body, &inference),
            )
        });
        for site in body.source_map.convention_sites() {
            for symbol in convention_resolutions(db, view, &inference, site) {
                found.insert((symbol, site.file_range(body_base), ReferenceKind::Operator));
            }
        }
        let narrowed: FxHashSet<_> = inference.smart_casts().iter().copied().collect();
        for (ptr, &expr) in body.source_map.expr_sources() {
            // Lowering maps a short Kotlin template entry to the name
            // inside a token. The range already excludes its dollar prefix.
            if ptr.kind() == SyntaxKind::STRING_REF {
                let range = ptr.file_range(body_base);
                let Some(name) = file.content(db).get(std::ops::Range::<usize>::from(range)) else {
                    continue;
                };
                let name = vlie_parse_queries::identifier_name(name);
                // The entry is the name itself, the implicit `it` included.
                if narrowed.contains(&expr) {
                    index.smart_casts.insert(range);
                }
                for symbol in resolutions(db, view, &body.body, &inference, expr) {
                    if spellings_of(db, view, &mut spellings, symbol)
                        .is_some_and(|spellings| spellings.spells(name))
                    {
                        found.insert((symbol, range, ReferenceKind::Read));
                        if kotlin {
                            record_nullness(db, &inference, expr, symbol, range, index);
                        }
                    }
                }
                continue;
            }
            for (label, symbol) in vlie_analysis_symbols::argument_labels::call_labels(
                db, view, &body, &inference, expr, root, body_base,
            ) {
                found.insert((symbol, label.text_range(), ReferenceKind::Read));
            }
            let symbols = resolutions(db, view, &body.body, &inference, expr);
            let mut operators = operator_resolutions(db, view, &inference, expr).peekable();
            // A smart cast narrows the call or access inside a safe call, which
            // is what the name denotes.
            let named = naming_expr(&body.body, expr);
            let smart_cast = narrowed.contains(&named);
            if kotlin
                && let Some((alias, token)) = vlie_analysis_symbols::spelling::expression_alias(
                    db,
                    file,
                    func,
                    &body.body,
                    &symbols,
                    expr,
                    || ptr.node_in_file(root, body_base),
                )
            {
                found.insert((alias, token.text_range(), ReferenceKind::TypeRef));
                continue;
            }
            // Most expressions resolve to nothing and need no node.
            if symbols.is_empty() && operators.peek().is_none() && !smart_cast {
                continue;
            }
            let Some(node) = ptr.node_in_file(root, body_base) else {
                continue;
            };
            for symbol in operators {
                if let Some(token) = spellings_of(db, view, &mut spellings, symbol)
                    .and_then(|spellings| operator_use(&node, spellings))
                {
                    found.insert((symbol, token.text_range(), ReferenceKind::Operator));
                }
            }
            let mut cast_symbol = false;
            for symbol in symbols {
                // A Java call names a Kotlin property by its accessor, and a
                // `new` expression its constructor by its class's name.
                let Some(used) = spellings_of(db, view, &mut spellings, symbol)
                    .and_then(|spellings| use_token(&node, spellings))
                else {
                    continue;
                };
                let token = match used {
                    UseToken::Name(token) => token,
                    UseToken::Operator(token) => {
                        found.insert((symbol, token.text_range(), ReferenceKind::Operator));
                        continue;
                    }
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
                                receiver_class(db, &body.body.exprs[named], &inference, *enclosing)
                            })
                            .flatten(),
                        expected: expected.get(&expr).copied(),
                    };
                    if context != UsageContext::default() {
                        contexts.insert(token.text_range(), context);
                    }
                }
                if inference.calls_java_property(named) {
                    index.property_callees.insert(token.text_range());
                }
                found.insert((symbol, token.text_range(), access(&node)));
                // A call of a value names the value, and returns another.
                if kotlin && inference.value_callee(named).is_none() {
                    record_nullness(db, &inference, named, symbol, token.text_range(), index);
                }
                if smart_cast {
                    cast_symbol = true;
                    index.smart_casts.insert(token.text_range());
                }
            }
            // The implicit `it` names no symbol, and is narrowed all the same.
            if smart_cast
                && !cast_symbol
                && let Some(token) = node
                    .descendants_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "it")
            {
                index.smart_casts.insert(token.text_range());
            }
        }
    }
}

/// Records at `range`, the name of `symbol` in `expr`, how the value it
/// reads or the call it names returns may be null.
fn record_nullness<'db>(
    db: &'db dyn Db,
    inference: &vlie_hir_queries::InferenceResult<'db>,
    expr: vlie_hir_queries::ExprId<'db>,
    symbol: DefKind<'db>,
    range: TextRange,
    index: &mut FileReferences<'db>,
) {
    // A type, a package or a constructor call is no value that may be null.
    if !matches!(
        symbol,
        DefKind::Local { .. } | DefKind::Field(_) | DefKind::Property(_) | DefKind::Function(_)
    ) {
        return;
    }
    let Some(ty) = inference.expr_types.get(expr) else {
        return;
    };
    let value = match ty.nullability(db) {
        Nullability::NotNull => return,
        Nullability::Nullable => ValueNullness::Nullable,
        Nullability::Unknown => ValueNullness::Platform,
    };
    index.nullness.insert(range, value);
}

/// The spellings of `symbol`, listed on its first use and kept in `known`.
fn spellings_of<'a, 'db>(
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    known: &'a mut FxHashMap<DefKind<'db>, Option<Spellings>>,
    symbol: DefKind<'db>,
) -> Option<&'a Spellings> {
    known
        .entry(symbol)
        .or_insert_with(|| Spellings::of_in(db, view, &symbol))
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

/// The packages and types each qualified name mentions, segment by segment,
/// those of Java module directives included.
fn qualified_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    found: &mut FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)>,
) {
    for reference in root.descendants() {
        if reference.kind() == SyntaxKind::MODULE_DIRECTIVE {
            for name in directive_type_names(&reference) {
                name_references(db, file, &reference, &name, ReferenceKind::TypeRef, found);
            }
            continue;
        }
        if !is_qualified_name(reference.kind()) {
            continue;
        }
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
        name_references(
            db,
            file,
            &reference,
            &name_segments(&reference),
            kind,
            found,
        );
    }
}

/// The packages and types that the qualified name `segments`, a use of
/// `kind` in `reference`, mentions.
fn name_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    reference: &SyntaxNode,
    segments: &[SyntaxToken],
    kind: ReferenceKind,
    found: &mut FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)>,
) {
    let Some(first) = segments.first() else {
        return;
    };
    let enclosing = enclosing_class_path(first);
    for end in 1..=segments.len() {
        let prefix = &segments[..end];
        let range = prefix[end - 1].text_range();
        if let Some(symbol) = qualified_symbol(db, file, reference.kind(), prefix, &enclosing) {
            found.insert((symbol, range, kind));
        }
        // An import's last name names the functions and properties of that
        // name too.
        if kind == ReferenceKind::Import && end == segments.len() {
            for symbol in imported_callables(db, file, prefix) {
                found.insert((symbol, range, kind));
            }
        }
    }
}

/// The packages and types the names of annotations mention, segment by
/// segment, and the elements a Java one names. The element values are among
/// the [`body_references`].
fn annotation_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    found: &mut FxHashSet<(DefKind<'db>, TextRange, ReferenceKind)>,
) {
    for node in root.descendants() {
        let (names, kind) = match node.kind() {
            SyntaxKind::ANNOTATION | SyntaxKind::KT_ANNOTATION_ENTRY => {
                (annotation_name(&node), ReferenceKind::TypeRef)
            }
            SyntaxKind::KT_VALUE_ARG => {
                let label = node.first_child().and_then(|key| name_of(&key));
                (label.into_iter().collect(), ReferenceKind::Read)
            }
            SyntaxKind::ANNOTATION_ELEM => {
                let key = node.first_child().and_then(|key| name_of(&key));
                (key.into_iter().collect(), ReferenceKind::Read)
            }
            _ => continue,
        };
        for name in names {
            if let Some(symbol) = in_annotation(db, file, &name) {
                found.insert((symbol, name.text_range(), kind));
            }
        }
    }
}

/// Records resolved KDoc links and Javadoc references, by what
/// document-link navigation reads them with.
fn documentation_references<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    root: &SyntaxNode,
    index: &mut FileReferences<'db>,
) {
    use vlie_analysis_documentation::documentation::{DocTarget, java, java_target, references, resolve_reference};
    let mut found: Vec<(TextRange, Option<DocTarget<'db>>)> = Vec::new();
    if file.language(db).is_kotlin() {
        for doc in root
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|token| token.kind() == SyntaxKind::DOC_COMMENT)
        {
            db.unwind_if_revision_cancelled();
            for range in references(&doc, file.language(db)) {
                let Some(name) = file.content(db).get(std::ops::Range::<usize>::from(range)) else {
                    continue;
                };
                let target =
                    resolve_reference(db, file, &doc, name, |_, _, _, args| args.is_none());
                found.push((range, target));
            }
        }
    } else {
        let targets = java::doc_reference_targets(db, file);
        found.extend(
            targets
                .iter()
                .map(|r| (r.range, java_target(db, file, &r.target))),
        );
        // The table has no order.
        found.sort_by_key(|(range, _)| range.start());
    }
    for (range, target) in found {
        let symbol = match target {
            Some(DocTarget::Symbol(symbol)) => symbol,
            Some(DocTarget::Local(target)) => {
                let Some(token) =
                    vlie_parse_queries::positioning::token_at_offset(root, target.focus_range.start())
                        .right_biased()
                else {
                    continue;
                };
                let Some(symbol) = vlie_analysis_symbols::navigation::declaration_symbol(db, file, &token) else {
                    continue;
                };
                symbol
            }
            None => continue,
        };
        index.documentation.entry(symbol).or_default().push(range);
    }
}

#[cfg(test)]
mod tests;

#[cfg(test)]
mod reference_index_tests {
    use super::*;
    use vlie_core::Language;
    use vlie_salsa::TestDb;

    // Model a workspace diagnostic-stage query that reads a closed file's
    // references while checking a declaration in a different file.
    #[salsa::tracked(returns(copy))]
    fn external_uses(db: &dyn Db, declaring: SourceFile, reader: SourceFile) -> usize {
        let index = file_references(db, reader);
        index
            .iter()
            .filter(|(symbol, _)| {
                vlie_analysis_symbols::navigation::def_location(db, symbol)
                    .is_some_and(|location| location.file == declaring.file_id(db))
            })
            .map(|(_, refs)| refs.len())
            .sum()
    }

    #[test]
    fn diagnostic_stage_reads_and_revalidates_another_files_index() {
        let mut db = TestDb::new();
        let (declaring, _) = db.add_file_at(
            "Target.java",
            "class Target { static void work() {} }",
            Language::Java,
        );
        let (reader, _) = db.add_file_at(
            "Reader.java",
            "class Reader { void f() { Target.work(); } }",
            Language::Java,
        );
        db.seal_workspace();
        let count = external_uses(db.db(), declaring, reader);
        assert!(count >= 1);
        db.set_file_text(reader, "class Reader { void f() {} }");
        assert_eq!(external_uses(db.db(), declaring, reader), 0);
    }
}
