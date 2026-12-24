// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Inlay hints (SPC-0860, ADR-0466): the inferred types the source doesn't
//! write, and the parameter names before literal arguments, in Java and
//! Kotlin.
//!
//! The hints read only what inference recorded for the bodies the requested
//! range touches. A binding's type comes from `binding_types`, a property's
//! from its value or getter, and an implicit `it`'s from its lambda's function
//! type. Parameter hints read the call's resolution. Each label part that
//! shows a class names it, so the editor can lead from `Helper` in
//! `: Map<String, Helper>` to its declaration.

use std::sync::Arc;

use rowan::{TextRange, TextSize};
use smol_str::SmolStr;
use vlie_common::{Language, SyntaxKind};
use vlie_def::TypeRef;
use vlie_hir::{
    BindingId, BodyWithSourceMap, DefKind, Expr, ExprId, FunctionLoc, LiteralKind, Pat, PatId,
    Stmt, UnaryOp,
};
use vlie_parser::SyntaxNode;
use vlie_salsa::{Db, SourceFile};
use vlie_types::{Type, TypeArg, TypeKind};

use crate::symbol::SymbolId;

/// What a hint shows.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum HintKind {
    /// An inferred type, after the name it annotates.
    Type,
    /// A parameter's name, before the argument it binds.
    Parameter,
}

/// One part of a hint's label.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct HintPart {
    /// The text.
    pub text: String,
    /// The declaration the part names: the class a type part shows, or the
    /// callee of a parameter hint.
    pub names: Option<SymbolId>,
}

/// One inlay hint.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct InlayHint {
    /// Where it shows.
    pub offset: TextSize,
    /// What it shows.
    pub kind: HintKind,
    /// Its label, in parts.
    pub parts: Vec<HintPart>,
}

impl InlayHint {
    /// The label as one string.
    pub fn label(&self) -> String {
        self.parts.iter().map(|part| part.text.as_str()).collect()
    }
}

/// Which kinds of hint the settings turn on (REQ-9937).
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct HintKinds {
    /// Type hints, `vlie.inlayHints.types`.
    pub types: bool,
    /// Parameter name hints, `vlie.inlayHints.parameterNames`.
    pub parameter_names: bool,
}

impl Default for HintKinds {
    fn default() -> Self {
        HintKinds {
            types: true,
            parameter_names: true,
        }
    }
}

/// What resolving a hint adds: where each part's declaration is, and the
/// documentation of its first named declaration (REQ-9938).
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct ResolvedHint {
    /// One entry per label part.
    pub destinations: Vec<Option<crate::Destination>>,
    /// The documentation, as CommonMark.
    pub tooltip: Option<String>,
}

/// Resolve a hint whose parts name `parts`, for a document in `language`.
pub fn resolve_hint(db: &dyn Db, parts: &[Option<SymbolId>], language: Language) -> ResolvedHint {
    let symbols: Vec<Option<DefKind<'_>>> = parts
        .iter()
        .map(|part| part.as_ref().and_then(|symbol| symbol.resolve(db)))
        .collect();
    let destinations = symbols
        .iter()
        .map(|symbol| {
            symbol
                .as_ref()
                .and_then(|s| crate::navigation::destination(db, None, s))
        })
        .collect();
    let tooltip = symbols
        .iter()
        .flatten()
        .next()
        // A symbol id resolves among the pool's copies, so its member index
        // counts theirs.
        .and_then(|symbol| {
            crate::hover::symbol_documentation(db, vlie_def::ClassViewKey::POOL, symbol, language)
        });
    ResolvedHint {
        destinations,
        tooltip,
    }
}

/// The hints of `file` whose offset lies in `range`, in offset order.
pub fn inlay_hints(
    db: &dyn Db,
    file: SourceFile,
    range: TextRange,
    kinds: HintKinds,
) -> Vec<InlayHint> {
    if !crate::semantic(db) || (!kinds.types && !kinds.parameter_names) {
        return Vec::new();
    }
    let mut hints = Vec::new();
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        if !touches(&body, range) {
            continue;
        }
        hints.extend(
            body_hints(db, func)
                .iter()
                .filter(|hint| match hint.kind {
                    HintKind::Type => kinds.types,
                    HintKind::Parameter => kinds.parameter_names,
                })
                .cloned(),
        );
    }
    hints.retain(|hint| range.contains_inclusive(hint.offset));
    hints.sort_by_key(|hint| hint.offset);
    hints.dedup();
    hints
}

/// Keep at most `cap` bodies' hints.
pub(crate) fn set_memo_capacity(db: &mut dyn Db, cap: usize) {
    body_hints::set_lru_capacity(db, cap);
}

/// Every hint of both kinds in the body `func`, computed once per
/// revision, so a request filters the hints by kind and range and a
/// repeated request, as an editor sends on every scroll, costs no walk.
#[salsa::tracked(lru = 128, returns(clone))]
fn body_hints<'db>(db: &'db dyn Db, func: FunctionLoc<'db>) -> Arc<[InlayHint]> {
    let Some(file) = db.lookup_file(func.file(db)) else {
        return Arc::from([]);
    };
    let kotlin = file.language(db) != Language::Java;
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let body = vlie_hir::function_body(db, func);
    let walk = std::panic::AssertUnwindSafe(|| {
        let mut found = Vec::new();
        let hinter = Hinter {
            db,
            func,
            body: &body,
            kotlin,
            root: &root,
        };
        hinter.type_hints(&mut found);
        hinter.parameter_hints(&mut found);
        found
    });
    match std::panic::catch_unwind(walk) {
        Ok(found) => found.into(),
        Err(payload) if payload.is::<salsa::Cancelled>() => std::panic::resume_unwind(payload),
        Err(_) => {
            tracing::warn!("inlay hints of a body panicked and were skipped");
            Arc::from([])
        }
    }
}

/// Whether any expression or binding of `body` lies in `range`, so a body
/// the request doesn't reach isn't inferred for it.
fn touches(body: &BodyWithSourceMap<'_>, range: TextRange) -> bool {
    let near = |r: TextRange| r.intersect(range).is_some();
    body.source_map.expr_map.keys().any(|ptr| near(ptr.range))
        || body.source_map.binding_names.values().any(|r| near(*r))
        || body.source_map.implicit_property_name.is_some_and(near)
}

struct Hinter<'a, 'db> {
    db: &'db dyn Db,
    func: FunctionLoc<'db>,
    body: &'a BodyWithSourceMap<'db>,
    kotlin: bool,
    root: &'a SyntaxNode,
}

impl<'db> Hinter<'_, 'db> {
    /// A hint after each binding whose declaration writes no type, and an
    /// `it` hint in each Kotlin lambda that names no parameter.
    fn type_hints(&self, out: &mut Vec<InlayHint>) {
        let inference = vlie_infer::inference(self.db, self.func);
        let source = &self.body.source_map;
        self.property_hint(self.func, source.implicit_property_name, out);
        for value in vlie_hir::class_init_property_values(self.db, self.func) {
            let body = vlie_hir::function_body(self.db, value);
            self.property_hint(value, body.source_map.implicit_property_name, out);
        }
        let mut untyped: Vec<BindingId<'db>> = Vec::new();
        for (_, stmt) in self.body.body.stmts.iter() {
            if let Stmt::Let { pat, type_ref, .. } = stmt
                && written_type(type_ref.as_ref()).is_none()
            {
                self.bindings_of(*pat, &mut untyped);
            }
        }
        for (expr, data) in self.body.body.exprs.iter() {
            let Expr::Lambda {
                params,
                param_types,
                ..
            } = data
            else {
                continue;
            };
            for (n, pat) in params.iter().enumerate() {
                let written = param_types.get(n).and_then(Option::as_ref);
                if written_type(written).is_none() {
                    self.bindings_of(*pat, &mut untyped);
                }
            }
            if self.kotlin && params.is_empty() {
                self.it_hint(&inference, expr, out);
            }
        }
        for binding in untyped {
            let Some(name) = source.binding_names.get(binding) else {
                continue;
            };
            let Some(ty) = inference.binding_types.get(binding) else {
                continue;
            };
            self.push_type_hint(out, name.end(), *ty);
        }
    }

    fn property_hint(
        &self,
        value: FunctionLoc<'db>,
        name: Option<TextRange>,
        out: &mut Vec<InlayHint>,
    ) {
        if let Some(name) = name
            && let Some(ty) = vlie_infer::property_type_from_body(self.db, value)
        {
            self.push_type_hint(out, name.end(), ty);
        }
    }

    fn push_type_hint(&self, out: &mut Vec<InlayHint>, offset: TextSize, ty: Type<'db>) {
        if let Some(parts) = self.type_parts(ty, ": ") {
            out.push(InlayHint {
                offset,
                kind: HintKind::Type,
                parts,
            });
        }
    }

    /// `it: T` after the `{` of a Kotlin lambda whose function type takes
    /// one parameter, which the lambda names implicitly.
    fn it_hint(
        &self,
        inference: &vlie_hir::InferenceResult<'db>,
        lambda: ExprId<'db>,
        out: &mut Vec<InlayHint>,
    ) {
        let Some(ty) = inference.expr_types.get(lambda) else {
            return;
        };
        let TypeKind::Function { params, .. } = ty.kind(self.db) else {
            return;
        };
        let ([it], Some(Some(ptr))) = (&params[..], self.body.source_map.expr_map_back.get(lambda))
        else {
            return;
        };
        let Some(offset) = lambda_brace_end(self.root, ptr.range) else {
            return;
        };
        let Some(parts) = self.type_parts(*it, "it: ") else {
            return;
        };
        out.push(InlayHint {
            offset,
            kind: HintKind::Type,
            parts,
        });
    }

    /// The bindings `pat` declares, a destructuring's entries included.
    fn bindings_of(&self, pat: PatId<'db>, out: &mut Vec<BindingId<'db>>) {
        match &self.body.body.pats[pat] {
            Pat::Bind { binding, subpat } => {
                out.push(*binding);
                if let Some(sub) = subpat {
                    self.bindings_of(*sub, out);
                }
            }
            // A destructuring entry with a written type keeps it.
            Pat::Destructure { fields, .. } => {
                for field in fields.iter() {
                    self.bindings_of(*field, out);
                }
            }
            Pat::Missing
            | Pat::Wild
            | Pat::Literal(_)
            | Pat::TypeTest { .. }
            | Pat::Or(_)
            | Pat::Path(_) => {}
        }
    }

    /// `prefix` and `ty` as label parts, or `None` for a type the hint
    /// can't show truthfully.
    fn type_parts(&self, ty: Type<'db>, prefix: &str) -> Option<Vec<HintPart>> {
        if !shown(self.db, ty) {
            return None;
        }
        let printer = vlie_infer::TypePrinter::new(self.db)
            .with_kotlin_style(self.kotlin)
            .with_max_depth(6);
        let mut parts = vec![HintPart {
            text: prefix.to_owned(),
            names: None,
        }];
        for part in printer.display_parts(ty) {
            let names = part
                .names
                .and_then(|tid| SymbolId::of(self.db, &DefKind::Type(tid)));
            match (parts.last_mut(), names) {
                (Some(last), None) if last.names.is_none() => last.text.push_str(&part.text),
                (_, names) => parts.push(HintPart {
                    text: part.text,
                    names,
                }),
            }
        }
        Some(parts)
    }

    /// A parameter's name before each literal or `null` argument of a call
    /// inference resolved (REQ-9935).
    fn parameter_hints(&self, out: &mut Vec<InlayHint>) {
        let inference = vlie_infer::inference(self.db, self.func);
        let Some(file) = self.db.lookup_file(self.func.file(self.db)) else {
            return;
        };
        let view = crate::navigation::view_of(self.db, file);
        for (expr, data) in self.body.body.exprs.iter() {
            let (args, names): (&[ExprId<'db>], &[Option<SmolStr>]) = match data {
                Expr::Call {
                    args, arg_names, ..
                } => (args, arg_names),
                Expr::New { args, .. } => (args, &[]),
                _ => continue,
            };
            let Some(member) = crate::signature::call_member(self.db, file, &inference, expr, data)
            else {
                continue;
            };
            let decl = crate::navigation::type_decl(self.db, view, member.owner);
            let Some(found) = decl.member(self.db, member.index) else {
                continue;
            };
            let params = crate::hover::parameters(self.db, view, member);
            let kind = crate::symbol::member_symbol(member.owner, &found);
            let callee = SymbolId::of(
                self.db,
                &crate::symbol::declared_symbol(self.db, view, &kind),
            );
            // Count from the end because a Kotlin facade can prepend an extension receiver.
            let trailing = match &found.kind {
                vlie_def::MemberDeclKind::Method { params, .. }
                | vlie_def::MemberDeclKind::Constructor { params, .. } => {
                    params.iter().rev().position(|p| p.is_vararg).unwrap_or(0)
                }
                _ => continue,
            };
            for (n, arg) in args
                .iter()
                .take(params.len().saturating_sub(trailing))
                .enumerate()
            {
                // A named argument shows its name already.
                if names.get(n).is_some_and(Option::is_some) {
                    continue;
                }
                // A vararg parameter's hint goes on its first argument only.
                let Some((Some(name), _)) = params.get(n) else {
                    continue;
                };
                let Some(start) = self.argument_start(*arg) else {
                    continue;
                };
                out.push(InlayHint {
                    offset: start,
                    kind: HintKind::Parameter,
                    parts: vec![HintPart {
                        text: format!("{name}:"),
                        names: callee.clone(),
                    }],
                });
            }
        }
    }

    /// Where the literal argument `arg` starts, when it is a literal or
    /// `null` written in a call's argument list: an operator or index
    /// desugared into a call has no argument list, so it gets no hint.
    fn argument_start(&self, arg: ExprId<'db>) -> Option<TextSize> {
        let literal = match &self.body.body.exprs[arg] {
            Expr::Literal(literal) => !matches!(literal.kind, LiteralKind::Unit),
            // A Kotlin string lowers to a concatenation of its parts, and
            // one with no template is a literal as the source writes it.
            Expr::StringConcat(parts) => parts
                .iter()
                .all(|part| matches!(self.body.body.exprs[*part], Expr::Literal(_))),
            Expr::UnaryOp {
                expr,
                op: UnaryOp::Neg,
            } => matches!(self.body.body.exprs[*expr], Expr::Literal(_)),
            _ => false,
        };
        if !literal {
            return None;
        }
        let ptr = self.body.source_map.expr_map_back.get(arg)?.as_ref()?;
        // A node's range starts at the trivia before it.
        let mut first = vlie_parser::positioning::token_at_offset(self.root, ptr.range.start())
            .right_biased()?;
        while first.kind().is_trivia() {
            first = first.next_token()?;
        }
        let mut token = first.prev_token();
        while let Some(t) = token.as_ref().filter(|t| t.kind().is_trivia()) {
            token = t.prev_token();
        }
        matches!(token?.kind(), SyntaxKind::L_PAREN | SyntaxKind::COMMA)
            .then_some(first.text_range().start())
    }
}

/// The end of the `{` that opens the lambda at `range` in `root`. A node's
/// range starts at the trivia before it, so the brace is the first token
/// after that trivia.
fn lambda_brace_end(root: &SyntaxNode, range: TextRange) -> Option<TextSize> {
    let start = crate::inline_values::identifier_start(root, range)?;
    let brace = vlie_parser::positioning::token_at_offset(root, start).right_biased()?;
    (brace.kind() == SyntaxKind::L_BRACE).then(|| brace.text_range().end())
}

/// The type a declaration writes, or `None` when it asks for inference: no
/// type, or Java's `var`.
fn written_type(type_ref: Option<&TypeRef>) -> Option<&TypeRef> {
    type_ref.filter(|ty| !ty.is_var())
}

/// Whether `ty` holds no error and no unsolved inference variable, so a
/// hint shows it truthfully.
fn shown(db: &dyn Db, ty: Type<'_>) -> bool {
    let arg = |arg: &TypeArg<'_>| match arg {
        TypeArg::Invariant(ty) | TypeArg::Covariant(ty) | TypeArg::Contravariant(ty) => {
            shown(db, *ty)
        }
        TypeArg::Star => true,
    };
    match ty.kind(db) {
        TypeKind::Error | TypeKind::InferVar { .. } => false,
        TypeKind::Never
        | TypeKind::Unit
        | TypeKind::Primitive(_)
        | TypeKind::IntegerLiteral(_)
        | TypeKind::TypeParam { .. }
        | TypeKind::Alias { .. } => true,
        TypeKind::Applied { args, outer, .. } => {
            args.iter().all(arg) && outer.is_none_or(|outer| shown(db, outer))
        }
        TypeKind::Array(element) => shown(db, *element),
        TypeKind::Function {
            receiver,
            params,
            ret,
            ..
        } => {
            receiver.is_none_or(|r| shown(db, r))
                && params.iter().all(|p| shown(db, *p))
                && shown(db, *ret)
        }
        TypeKind::Intersection(parts) => parts.iter().all(|p| shown(db, *p)),
        TypeKind::Flexible { lower, .. } => shown(db, *lower),
        TypeKind::Captured { upper, lower, .. } => {
            shown(db, *upper) && lower.is_none_or(|l| shown(db, l))
        }
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    /// Each hint as the five characters of the ASCII text before it and its
    /// label.
    fn hints(db: &TestDb, file: SourceFile, kinds: HintKinds) -> Vec<(String, String)> {
        let text = file.content(db.db());
        let all = TextRange::up_to(TextSize::of(&**text));
        inlay_hints(db.db(), file, all, kinds)
            .into_iter()
            .map(|hint| {
                let at = usize::from(hint.offset);
                (text[at.saturating_sub(5)..at].to_owned(), hint.label())
            })
            .collect()
    }

    fn labels(db: &TestDb, file: SourceFile) -> Vec<String> {
        let text = file.content(db.db());
        let all = TextRange::up_to(TextSize::of(&**text));
        inlay_hints(db.db(), file, all, HintKinds::default())
            .into_iter()
            .map(|hint| hint.label())
            .collect()
    }

    /// REQ-8481, REQ-8482: a Java `var` local and a bare lambda parameter
    /// get their types, and a typed local gets none.
    #[test]
    fn java_var_and_lambda_parameters_get_their_types() {
        let text = "class Box {}\ninterface Sizer { int size(Box b); }\nclass A {\n  void f() {\n    var s = new Box();\n    Box t = new Box();\n    Sizer len = x -> 1;\n  }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let found = hints(
            &db,
            file,
            HintKinds {
                types: true,
                parameter_names: false,
            },
        );
        assert_eq!(
            found,
            [
                ("var s".to_owned(), ": Box".to_owned()),
                ("n = x".to_owned(), ": Box".to_owned()),
            ]
        );
    }

    /// REQ-8481, REQ-8482: a Kotlin local, a destructuring entry and a
    /// lambda parameter get their types. An implicit `it` gets none until
    /// inference types it (BUG-0832), so its lambda shows no hint.
    #[test]
    fn kotlin_locals_and_lambdas_get_their_types() {
        let text = "class Box\nclass Pair(val a: Box, val b: Box) {\n    operator fun component1() = a\n    operator fun component2() = b\n}\nfun f(p: Pair) {\n    val n = 1\n    val typed: Int = 2\n    val (x, y) = p\n    val g: (Box) -> Int = { s -> 1 }\n    val h: (Box) -> Int = { 2 }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let found = labels(&db, file);
        assert_eq!(
            found,
            [": Int", ": Box", ": Box", ": Box", "it: Box"],
            "{found:?}"
        );
    }

    /// An `it` hint goes right after its lambda's `{`, past the trivia the
    /// lambda node's range starts with.
    #[test]
    fn an_it_hint_goes_after_the_lambdas_brace() {
        let text = "fun f() {\n    val h: (Int) -> Int = /* one */ { 2 }\n    listOf(1).map  {\n it }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let root = SyntaxNode::new_root(
            vlie_parser::queries::full_cst(db.db(), file)
                .green()
                .clone(),
        );
        let braces: Vec<usize> = text
            .match_indices('{')
            .skip(1)
            .map(|(at, _)| at + 1)
            .collect();
        let mut found = Vec::new();
        for func in crate::navigation::file_bodies(db.db(), file) {
            let body = vlie_hir::function_body(db.db(), func);
            for (expr, data) in body.body.exprs.iter() {
                if !matches!(data, Expr::Lambda { .. }) {
                    continue;
                }
                let ptr = body
                    .source_map
                    .expr_map_back
                    .get(expr)
                    .unwrap()
                    .as_ref()
                    .unwrap();
                found.push(lambda_brace_end(&root, ptr.range).map(usize::from));
            }
        }
        found.sort();
        assert_eq!(found, braces.iter().map(|&b| Some(b)).collect::<Vec<_>>());
    }

    #[test]
    fn library_parameter_names_come_from_method_parameters() {
        use std::io::Write;

        let dir = tempfile::tempdir().unwrap();
        let source = dir.path().join("Client.java");
        std::fs::write(&source, "package lib; public class Client { public static void send(int timeout, boolean retry) {} }").unwrap();
        let status = std::process::Command::new("javac")
            .arg("-parameters")
            .arg("-d")
            .arg(dir.path())
            .arg(source)
            .status();
        if status
            .as_ref()
            .is_err_and(|e| e.kind() == std::io::ErrorKind::NotFound)
        {
            assert!(std::env::var_os("CI").is_none(), "javac is required in CI");
            return;
        }
        assert!(status.unwrap().success());
        let jar = dir.path().join("client.jar");
        let mut zip = zip::ZipWriter::new(std::fs::File::create(&jar).unwrap());
        zip.start_file("lib/Client.class", zip::write::SimpleFileOptions::default())
            .unwrap();
        zip.write_all(&std::fs::read(dir.path().join("lib/Client.class")).unwrap())
            .unwrap();
        zip.finish().unwrap();
        let mut db = TestDb::new();
        let jars = vec![vlie_salsa::JarEntry::new(jar, [83; 16])].into();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let file = db
            .add_java("import lib.Client; class A { void f() { Client.send(10, true); } }")
            .0;
        db.seal_workspace();
        assert_eq!(labels(&db, file), ["timeout:", "retry:"]);
    }

    #[test]
    fn a_trailing_parameter_is_not_a_second_vararg_hint() {
        let mut db = TestDb::new();
        let file = db
            .add_kotlin(
                "fun join(vararg values: Int, end: String) {}\nfun f() { join(1, 2, end = \"\") }",
            )
            .0;
        db.seal_workspace();
        assert_eq!(labels(&db, file), ["values:"]);
    }

    #[test]
    fn kotlin_library_constructors_use_metadata_names() {
        let Some(stdlib) = vlie_stubs::detect_kotlin_stdlib() else {
            assert!(std::env::var_os("CI").is_none());
            return;
        };
        let mut db = TestDb::new();
        let jars = vec![vlie_salsa::JarEntry::new(stdlib, [84; 16])].into();
        let classpath = vlie_salsa::ClasspathInput::new(db.db(), jars);
        db.db_mut().set_classpath(classpath);
        let file = db
            .add_kotlin("import kotlin.Pair\nfun f() { Pair(1, 2) }")
            .0;
        db.seal_workspace();
        assert_eq!(labels(&db, file), ["first:", "second:"]);
    }

    /// REQ-9935: literals get hints while variable and named arguments do not.
    #[test]
    fn literal_arguments_get_parameter_names() {
        let java = "class A {\n  void connect(String host, int timeout) {}\n  void f(String h) { connect(h, 30); }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(java).0;
        db.seal_workspace();
        let found = hints(
            &db,
            file,
            HintKinds {
                types: false,
                parameter_names: true,
            },
        );
        assert_eq!(found, [("t(h, ".to_owned(), "timeout:".to_owned())]);
        let kotlin = "fun connect(host: String, timeout: Int, retry: Boolean) {}\nfun f(h: String) { connect(h, 30, retry = true) }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(kotlin).0;
        db.seal_workspace();
        assert_eq!(labels(&db, file), ["timeout:"]);
    }

    /// BUG-0927: a Kotlin string with no template is a literal argument
    /// (REQ-9935).
    #[test]
    fn kotlin_string_arguments_get_parameter_names() {
        let kotlin = "fun greet(name: String, times: Int) {}\nfun f() { greet(\"x\", 2) }\n";
        let mut db = TestDb::new();
        let file = db.add_kotlin(kotlin).0;
        db.seal_workspace();
        assert_eq!(labels(&db, file), ["name:", "times:"]);
    }

    /// REQ-9937: each kind turns off on its own.
    #[test]
    fn each_kind_turns_off_on_its_own() {
        let text = "class A {\n  void take(int n) {}\n  void f() { var s = \"x\"; take(1); }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let all = TextRange::up_to(TextSize::of(text));
        let only = |types, parameter_names| {
            inlay_hints(
                db.db(),
                file,
                all,
                HintKinds {
                    types,
                    parameter_names,
                },
            )
            .into_iter()
            .map(|h| h.kind)
            .collect::<Vec<_>>()
        };
        assert_eq!(only(true, false), [HintKind::Type]);
        assert_eq!(only(false, true), [HintKind::Parameter]);
        assert!(only(false, false).is_empty());
    }

    /// ADR-0466: a type part names its class, so the editor can lead to it.
    #[test]
    fn a_type_part_names_its_class() {
        let text = "class Helper {}\nclass Bag<T> { T first() { return null; } }\nclass A {\n  void f(Bag<Helper> given) { var h = given; }\n}\n";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let all = TextRange::up_to(TextSize::of(text));
        let found = inlay_hints(db.db(), file, all, HintKinds::default());
        let hint = found.iter().find(|h| h.kind == HintKind::Type).unwrap();
        let named: Vec<(&str, bool)> = hint
            .parts
            .iter()
            .map(|p| (p.text.as_str(), p.names.is_some()))
            .collect();
        assert_eq!(
            named,
            [
                (": ", false),
                ("Bag", true),
                ("<", false),
                ("Helper", true),
                (">", false)
            ]
        );
    }
}
