// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The reference index of one file (SPC-0290): what inference and type
//! resolution say each of its names denotes.

use std::sync::Arc;

use rowan::TextRange;
use rustc_hash::{FxHashMap, FxHashSet};
use vlie_common::SyntaxKind;
use vlie_def::ClassViewKey;
use vlie_hir::DefKind;
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, DeclOrigin, SourceFile, TypeId};
use vlie_types::Nullability;

use crate::navigation::{
    annotation_name, enclosing_class_path, imported_callables, in_annotation, is_qualified_name,
    is_type_arguments, name_of, name_segments, qualified_symbol,
};
use crate::spelling::{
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
    /// The names a smart cast narrows where they stand.
    smart_casts: FxHashSet<TextRange>,
    /// The Kotlin callees that name the property of a Java getter whose
    /// value the call takes, `callback` in `r.callback(1)`.
    property_callees: FxHashSet<TextRange>,
    /// The Kotlin names whose value may be null.
    nullness: FxHashMap<TextRange, ValueNullness>,
}

/// The context of each use that has one, by the range of its name.
pub(crate) type UsageContexts<'db> = FxHashMap<TextRange, UsageContext<'db>>;

impl<'db> FileReferences<'db> {
    /// The references to `symbol`, in source order.
    pub fn of(&self, symbol: &DefKind<'db>) -> &[(TextRange, ReferenceKind)] {
        self.refs.get(symbol).map_or(&[], Vec::as_slice)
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

    /// Every symbol the file names, with its references, in no fixed order.
    pub fn iter(&self) -> impl Iterator<Item = (&DefKind<'db>, &[(TextRange, ReferenceKind)])> {
        self.refs
            .iter()
            .map(|(symbol, refs)| (symbol, refs.as_slice()))
    }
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
// trait, and the `text_size::TextRange` the map and sets of `FileReferences`
// hold beside `'db` data, as is the `ValueNullness` of the nullness map, a
// fieldless enum. An `Idx<T>` is a `u32` plus a `PhantomData<fn() -> T>`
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
    let mut index = FileReferences::default();
    body_references(db, file, &root, &mut found, &mut index, contexts);
    qualified_references(db, file, &root, &mut found);
    annotation_references(db, file, &root, &mut found);
    for (symbol, range, kind) in found {
        index.refs.entry(symbol).or_default().push((range, kind));
    }
    for list in index.refs.values_mut() {
        list.sort_by_key(|(range, _)| range.start());
    }
    index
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

#[cfg(test)]
thread_local! {
    /// The bodies this thread has read usage contexts from.
    pub(crate) static CONTEXT_BODIES: std::cell::Cell<usize> = const { std::cell::Cell::new(0) };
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
    let view = crate::navigation::view_of(db, file);
    // Java's types state no nullness, so only Kotlin reads one from them.
    let kotlin = file.language(db).is_kotlin();
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let inference = vlie_infer::inference(db, func);
        let of_uses = contexts.is_some().then(|| {
            #[cfg(test)]
            CONTEXT_BODIES.set(CONTEXT_BODIES.get() + 1);
            (
                enclosing_class(db, file, func),
                expected_classes(db, file, &body, &inference),
            )
        });
        for site in &body.source_map.convention_sites {
            for symbol in convention_resolutions(db, view, &inference, site) {
                found.insert((symbol, site.range, ReferenceKind::Operator));
            }
        }
        let narrowed: FxHashSet<_> = inference.smart_casts().iter().copied().collect();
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
                // The entry is the name itself, the implicit `it` included.
                if narrowed.contains(&expr) {
                    index.smart_casts.insert(ptr.range);
                }
                for symbol in resolutions(db, view, &body.body, &inference, expr) {
                    if spellings_of(db, view, &mut spellings, symbol)
                        .is_some_and(|spellings| spellings.spells(name))
                    {
                        found.insert((symbol, ptr.range, ReferenceKind::Read));
                        if kotlin {
                            record_nullness(db, &inference, expr, symbol, ptr.range, index);
                        }
                    }
                }
                continue;
            }
            for (label, symbol) in
                crate::argument_labels::call_labels(db, view, &body, &inference, expr, root)
            {
                found.insert((symbol, label.text_range(), ReferenceKind::Read));
            }
            let symbols = resolutions(db, view, &body.body, &inference, expr);
            let mut operators = operator_resolutions(db, view, &inference, expr).peekable();
            // A smart cast narrows the call or access inside a safe call, which
            // is what the name denotes.
            let named = naming_expr(&body.body, expr);
            let smart_cast = narrowed.contains(&named);
            if kotlin
                && let Some((alias, token)) = crate::spelling::expression_alias(
                    db,
                    file,
                    func,
                    &body.body,
                    &symbols,
                    expr,
                    || ptr.to_node(root),
                )
            {
                found.insert((alias, token.text_range(), ReferenceKind::TypeRef));
                continue;
            }
            // Most expressions resolve to nothing and need no node.
            if symbols.is_empty() && operators.peek().is_none() && !smart_cast {
                continue;
            }
            let Some(node) = ptr.to_node(root) else {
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
    inference: &vlie_hir::InferenceResult<'db>,
    expr: vlie_hir::ExprId<'db>,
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
            let range = prefix[end - 1].text_range();
            if let Some(symbol) = qualified_symbol(db, file, reference.kind(), prefix, &enclosing) {
                found.insert((symbol, range, kind));
            }
            // An import's last name names the functions and properties of
            // that name too.
            if kind == ReferenceKind::Import && end == segments.len() {
                for symbol in imported_callables(db, file, prefix) {
                    found.insert((symbol, range, kind));
                }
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

#[cfg(test)]
pub(crate) mod tests {
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use super::*;
    use crate::references::find_references;
    use crate::references::tests::{at, refs};
    use crate::symbol_at;

    /// REQ-1334: an annotation refers to its type in both languages, so a
    /// rename reaches each use, and a Java one to each element it names.
    #[test]
    fn annotations_refer_to_their_types_and_elements() {
        let java = "package p;\n@interface Ann { int n() default 0; }\n\
                    @Ann class A { @p.Ann(n = 2) void f() {} }\n";
        let kotlin = "package p\n@Ann class K { @get:Ann val a = 1 }\n@[Ann] fun g() {}\n";
        let mut db = TestDb::new();
        let file = db
            .add_file_at("p/A.java", java, vlie_salsa::Language::Java)
            .0;
        let other = db
            .add_file_at("p/k.kt", kotlin, vlie_salsa::Language::Kotlin)
            .1;
        db.seal_workspace();
        let id = file.file_id(db.db());
        let uses = |needle: &str| -> Vec<(vlie_common::FileId, TextSize)> {
            refs(&db, file, java, needle, 0, false)
                .into_iter()
                .map(|(file, start, _)| (file, start))
                .collect()
        };
        assert_eq!(
            uses("Ann {"),
            [
                (id, at(java, "Ann class", 0)),
                (id, at(java, "Ann(n", 0)),
                (other, at(kotlin, "Ann class", 0)),
                (other, at(kotlin, "Ann val", 0)),
                (other, at(kotlin, "Ann]", 0)),
            ]
        );
        assert_eq!(uses("n()"), [(id, at(java, "n = 2", 0))]);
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

    /// A call of a local value has no expression for its callee.
    #[test]
    fn a_local_value_is_found_at_its_calls() {
        let text = "fun f() { var run = {}\n  run()\n  val o = object { fun g() = run() }\n}";
        let mut db = TestDb::new();
        let (file, id) = db.add_kotlin(text);
        db.seal_workspace();
        let run = |nth| at(text, "run", nth);
        assert_eq!(
            refs(&db, file, text, "run", 1, true),
            [
                (id, run(0), ReferenceKind::Declaration),
                (id, run(1), ReferenceKind::Read),
                (id, run(2), ReferenceKind::Read),
            ]
        );
    }

    /// REQ-9905, REQ-9930: an infix call spells its function between its
    /// operands, and a call of a value spells the value, whose name is also
    /// where it calls the value's `invoke`.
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
        assert_eq!(
            refs(&db, file, text, "invoke()", 0, false),
            [(id, at(text, "v() }", 0), ReferenceKind::Operator)]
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
}
