// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature help (SPC-0310): the overloads of the call around the cursor
//! and the parameter the cursor is at.

use rowan::{TextRange, TextSize};
use vlie_common::{Language, SyntaxKind};
use vlie_def::MemberDeclKind;
use vlie_hir::{DefKind, MemberId};
use vlie_parser::SyntaxNode;
use vlie_salsa::TypeId;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};
use vlie_types::Type;

use crate::access::Access;
use crate::implementation::{all_supertypes, class_of};

use crate::hover::{param_text, parameters};
use crate::navigation::type_decl;

mod source;

/// One overload as signature help shows it.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Signature {
    /// The whole signature, such as `twice(int n, int m)`.
    pub label: String,
    /// Each parameter's place in `label`, by byte offsets.
    pub parameters: Vec<(u32, u32)>,
    /// Whether the last parameter takes any number of arguments.
    pub variadic: bool,
    /// The doc comment, as CommonMark.
    pub documentation: Option<String>,
}

/// The signatures of the call around the cursor.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct SignatureHelp {
    /// Every overload of the callee.
    pub signatures: Vec<Signature>,
    /// The overload inference chose, or the first that takes the argument
    /// at the cursor (REQ-1369).
    pub active_signature: usize,
    /// The index of the argument at the cursor, counted by the commas
    /// before it at the call's own level.
    pub active_parameter: usize,
}

/// Signature help at `offset`: the innermost call whose `(` precedes the
/// cursor, so in `outer(inner(|))` it is `inner` (REQ-1370).
pub fn signature_help(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<SignatureHelp> {
    let level = db.availability();
    if level == AvailabilityLevel::Lexical {
        return None;
    }
    let parse = vlie_parser::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let token = vlie_parser::positioning::token_at_offset(&root, offset).left_biased()?;
    let arguments = token.parent_ancestors().find(|n| {
        matches!(
            n.kind(),
            SyntaxKind::ARG_LIST | SyntaxKind::KT_VALUE_ARG_LIST
        ) && n
            .first_token()
            .is_some_and(|open| open.text() == "(" && open.text_range().end() <= offset)
            && n.last_token()
                .is_none_or(|close| close.text() != ")" || offset <= close.text_range().start())
    })?;
    let call = arguments.parent()?;
    let arguments = Arguments::of(arguments, offset);
    if level < AvailabilityLevel::FullSemantic {
        return source::source_help(db, file, &arguments, level);
    }
    let access = Access::at(db, file, &root, call.text_range().start());
    let view = access.view;
    let (resolved, overloads) = match call_resolution(&access, call.text_range()) {
        Some(call) => (call.resolved, call.overloads),
        // A `new` expression inference couldn't resolve, such as one still
        // being typed, lists the created class's constructors.
        None => (
            None,
            constructors(&access, created_type(db, file, call.text_range())?),
        ),
    };
    if overloads.is_empty() {
        return None;
    }
    let kotlin = file.language(db) != Language::Java;
    let signatures: Vec<Signature> = overloads
        .iter()
        .map(|&m| signature(db, view, m, kotlin))
        .collect();
    // The overload inference chose, while it takes every argument the call
    // has, and otherwise the one the arguments fit best.
    let active_signature = overloads
        .iter()
        .position(|m| Some(*m) == resolved)
        .filter(|&i| takes(&signatures[i], arguments.last))
        .or_else(|| best_fit(&signatures, &arguments, |_| true))
        .unwrap_or(0);
    // A Kotlin named argument stands for the parameter it names, wherever
    // it sits in the list.
    let active_parameter = argument_name(&arguments.node, arguments.active)
        .and_then(|named| {
            parameters(db, view, overloads[active_signature])
                .iter()
                .position(|(name, _)| name.as_deref() == Some(named.as_str()))
        })
        .unwrap_or(arguments.active);
    Some(SignatureHelp {
        signatures,
        active_signature,
        active_parameter,
    })
}

/// A call's argument list, with where the cursor is in it.
struct Arguments {
    /// The list, parentheses included.
    node: SyntaxNode,
    /// The index of the argument at the cursor.
    active: usize,
    /// The index of the call's last argument or of the one at the cursor,
    /// whichever is later: an overload that fits takes every argument the
    /// call has, the ones after the cursor too.
    last: usize,
    /// How many arguments the call has, an empty one before a comma
    /// included.
    count: usize,
}

impl Arguments {
    fn of(node: SyntaxNode, offset: TextSize) -> Arguments {
        let tokens: Vec<_> = node
            .children_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|t| t.text() == ",")
            .map(|t| t.text_range().end())
            .collect();
        let active = tokens.iter().filter(|&&end| end <= offset).count();
        let written = node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .any(|t| !t.kind().is_trivia() && !matches!(t.text(), "(" | ")"));
        Arguments {
            active,
            last: active.max(tokens.len()),
            count: if written { tokens.len() + 1 } else { 0 },
            node,
        }
    }
}

/// The overload of `signatures` the call's arguments fit best, among those
/// `fits` allows: the first that takes exactly as many arguments as the
/// call has, else the first that takes them all (REQ-1369, REQ-8777).
fn best_fit(
    signatures: &[Signature],
    arguments: &Arguments,
    fits: impl Fn(usize) -> bool,
) -> Option<usize> {
    let exact = |s: &Signature| {
        s.parameters.len() == arguments.count
            || (s.variadic && arguments.count + 1 >= s.parameters.len())
    };
    let allowed = || (0..signatures.len()).filter(|&i| fits(i));
    allowed()
        .find(|&i| exact(&signatures[i]))
        .or_else(|| allowed().find(|&i| takes(&signatures[i], arguments.last)))
        .or_else(|| allowed().next())
        .or((!signatures.is_empty()).then_some(0))
}

/// The name the `index`-th argument of `arguments` gives, as in Kotlin's
/// `times = 2`.
fn argument_name(arguments: &SyntaxNode, index: usize) -> Option<String> {
    let argument = arguments
        .children()
        .filter(|n| n.kind() == SyntaxKind::KT_VALUE_ARG)
        .nth(index)?;
    let mut tokens = argument
        .descendants_with_tokens()
        .filter_map(rowan::NodeOrToken::into_token)
        .filter(|t| !t.kind().is_trivia());
    let name = tokens.next().filter(|t| t.kind() == SyntaxKind::IDENT)?;
    tokens
        .next()
        .is_some_and(|t| t.text() == "=")
        .then(|| name.text().to_owned())
}

/// Whether `signature` has a parameter at `index`.
fn takes(signature: &Signature, index: usize) -> bool {
    index < signature.parameters.len() || signature.variadic
}

struct Call<'db> {
    resolved: Option<MemberId<'db>>,
    overloads: Vec<MemberId<'db>>,
}

/// The method or constructor at the call site and the alternatives in scope.
fn call_resolution<'db>(access: &Access<'db>, range: TextRange) -> Option<Call<'db>> {
    let db = access.db;
    let file = access.file;
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_map
            .iter()
            .find(|(p, _)| p.range == range)
        else {
            continue;
        };
        let inference = vlie_infer::inference(db, func);
        let data = &body.body.exprs[expr];
        let resolved = call_member(db, file, &inference, expr, data);
        let receiver = match data {
            vlie_hir::Expr::Call {
                receiver: Some(id), ..
            } => inference.expr_types.get(*id),
            _ => None,
        };
        if let Some(member) = resolved {
            return Some(Call {
                resolved,
                overloads: overloads(access, member, receiver),
            });
        }
        // A qualified extension call may lack a member resolution, including
        // while the argument list is still incomplete.
        if file.language(db) != Language::Java
            && let Some(receiver) = receiver
            && let vlie_hir::Expr::Call {
                method_name, args, ..
            } = data
        {
            let mut candidates = Vec::new();
            extensions(access, receiver, method_name, &mut candidates);
            let resolved = candidates.iter().copied().find(|id| {
                let params = parameters(db, access.view, *id);
                let mut checker = vlie_infer::SubtypeChecker::new(db, access.view);
                let vlie_salsa::DeclOrigin::Source(source) = id.owner.origin(db) else {
                    return false;
                };
                let Some(source) = db.lookup_file(source) else {
                    return false;
                };
                let imports = vlie_resolve::file_import_map(db, source);
                params.len() == args.len()
                    && params.iter().zip(args.iter()).all(|((_, ty), &arg)| {
                        let ty = vlie_infer::resolve_type_ref_with_owner(db, &imports, ty, None);
                        !ty.has_error(db)
                            && inference.expr_types.get(arg).is_some_and(|actual| {
                                !actual.has_error(db) && checker.is_subtype(actual, ty)
                            })
                    })
            });
            return Some(Call {
                resolved,
                overloads: candidates,
            });
        }
        return None;
    }
    None
}

/// A Kotlin constructor call can carry just its constructed type. Only
/// identify a specific constructor when the argument count is unambiguous.
pub(crate) fn call_member<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    inference: &vlie_hir::InferenceResult<'db>,
    expr: vlie_hir::ExprId<'db>,
    data: &vlie_hir::Expr<'db>,
) -> Option<MemberId<'db>> {
    if let Some(resolved) = inference
        .call_resolutions
        .get(expr)
        .or_else(|| inference.constructor_resolution(expr))
    {
        return match resolved.kind {
            DefKind::Function(m) | DefKind::Constructor(m) => Some(m),
            _ => None,
        };
    }
    let vlie_hir::Expr::Call {
        method_name,
        receiver: None,
        args,
        ..
    } = data
    else {
        return None;
    };
    if file.language(db) == Language::Java {
        return None;
    }
    let owner = class_of(db, inference.expr_types.get(expr)?)?;
    if owner.fqn(db).class_path.last()? != method_name {
        return None;
    }
    let decl = type_decl(db, crate::navigation::view_of(db, file), owner);
    let members = decl.members(db);
    let mut matching = members.iter().filter(|m| {
        matches!(m.kind, MemberDeclKind::Constructor { .. })
            && decl.member_param_count(db, m.member_index) == Some(args.len())
    });
    let member = matching.next()?;
    matching
        .next()
        .is_none()
        .then(|| MemberId::new(owner, member.member_index))
}

/// The class inference gave the `new` expression at `range`.
fn created_type<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    range: TextRange,
) -> Option<vlie_salsa::TypeId<'db>> {
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let Some((_, &expr)) = body
            .source_map
            .expr_map
            .iter()
            .find(|(p, _)| p.range == range)
        else {
            continue;
        };
        if !matches!(body.body.exprs[expr], vlie_hir::Expr::New { .. }) {
            return None;
        }
        let inference = vlie_infer::inference(db, func);
        let ty = inference.expr_types.get(expr)?;
        return match ty.kind(db) {
            vlie_types::TypeKind::Applied { base, .. } => Some(*base),
            _ => None,
        };
    }
    None
}

/// The constructors `owner` declares.
fn constructors<'db>(access: &Access<'db>, owner: TypeId<'db>) -> Vec<MemberId<'db>> {
    let db = access.db;
    type_decl(db, access.view, owner)
        .members(db)
        .iter()
        .filter(|m| {
            matches!(m.kind, MemberDeclKind::Constructor { .. }) && access.member(owner, owner, m)
        })
        .map(|m| MemberId::new(owner, m.member_index))
        .collect()
}

fn overloads<'db>(
    access: &Access<'db>,
    member: MemberId<'db>,
    receiver: Option<Type<'db>>,
) -> Vec<MemberId<'db>> {
    let db = access.db;
    let view = access.view;
    let decl = type_decl(db, view, member.owner);
    let Some(target) = decl.member(db, member.index) else {
        return vec![member];
    };
    if matches!(target.kind, MemberDeclKind::Constructor { .. }) {
        return constructors(access, member.owner);
    }
    let receiver_id = receiver.and_then(|ty| class_of(db, ty));
    let root = receiver_id
        .or_else(|| {
            access.classes.iter().copied().find(|&id| {
                id == member.owner || all_supertypes(db, view, id).contains(&member.owner)
            })
        })
        .unwrap_or(member.owner);
    let mut out = Vec::new();
    let mut seen = rustc_hash::FxHashSet::default();
    for owner in std::iter::once(root).chain(all_supertypes(db, view, root)) {
        let owner_decl = type_decl(db, view, owner);
        for m in owner_decl.members_by_name(db, &target.name).iter() {
            if !matches!(m.kind, MemberDeclKind::Method { .. }) || !access.member(root, owner, m) {
                continue;
            }
            let id = MemberId::new(owner, m.member_index);
            if owner_decl.is_kotlin_file_facade(db) && extension_type(db, id).is_some() {
                continue;
            }
            // Erase in the receiver's view, after substituting inherited type
            // arguments. An unresolved parameter cannot prove an override.
            if let Some(erased) =
                vlie_infer::erased_parameter_names(db, view, root, owner, m.member_index)
                && !seen.insert(erased)
            {
                continue;
            }
            out.push(id);
        }
    }
    if access.file.language(db) != Language::Java
        && let Some(receiver) = receiver
    {
        extensions(access, receiver, target.name.as_str(), &mut out);
    }
    out
}

fn extension_type<'db>(db: &'db dyn Db, id: MemberId<'db>) -> Option<Type<'db>> {
    let vlie_salsa::DeclOrigin::Source(source) = id.owner.origin(db) else {
        return None;
    };
    let file = db.lookup_file(source)?;
    let tree = vlie_def::queries::item_tree(db, file);
    let vlie_def::Item::Function(function) = tree.items.get(id.index as usize)? else {
        return None;
    };
    Some(vlie_infer::resolve_type_ref_with_owner(
        db,
        &vlie_resolve::file_import_map(db, file),
        function.receiver_type.as_ref()?,
        None,
    ))
}

/// Probe only the current package and packages imported at the call site.
fn extensions<'db>(
    access: &Access<'db>,
    receiver: Type<'db>,
    name: &str,
    out: &mut Vec<MemberId<'db>>,
) {
    let db = access.db;
    let file = access.file;
    let tree = vlie_def::queries::item_tree(db, file);
    let mut lookups = vec![(crate::navigation::file_package(db, file).to_string(), name)];
    for import in &tree.imports {
        let (package, declared) = match import {
            vlie_def::ImportItem::Named { path, alias, .. } => {
                let Some((declared, package)) = path.split_last() else {
                    continue;
                };
                if alias.as_ref().unwrap_or(declared).as_str() != name {
                    continue;
                }
                (package, declared.as_str())
            }
            vlie_def::ImportItem::Star { path, .. } => (path.as_ref(), name),
            _ => continue,
        };
        lookups.push((
            package
                .iter()
                .map(|n| n.as_str())
                .collect::<Vec<_>>()
                .join("."),
            declared,
        ));
    }
    let mut checker = vlie_infer::SubtypeChecker::new(db, access.view);
    let from = file.file_id(db);
    for (package, declared) in lookups {
        for candidate in vlie_def::source_package_members(db, from, &package, declared)
            .into_iter()
            .filter(|m| m.is_extension && m.is_function)
        {
            let id = MemberId::new(candidate.facade, candidate.item_index);
            if out.contains(&id) {
                continue;
            }
            let decl = type_decl(db, access.view, id.owner);
            if let Some(method) = decl.member(db, id.index)
                && access.member(id.owner, id.owner, &method)
                && let Some(expected) = extension_type(db, id)
                && !expected.has_error(db)
                && !receiver.has_error(db)
                && checker.is_subtype(receiver, expected)
            {
                out.push(id);
            }
        }
    }
}

fn signature<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> Signature {
    let decl = type_decl(db, view, member.owner);
    let found = decl.member(db, member.index);
    let symbol = if found
        .as_ref()
        .is_some_and(|m| matches!(m.kind, MemberDeclKind::Constructor { .. }))
    {
        DefKind::Constructor(member)
    } else {
        DefKind::Function(member)
    };
    let name = match found.as_ref().map(|m| &m.kind) {
        Some(MemberDeclKind::Constructor { .. }) | None => member
            .owner
            .fqn(db)
            .class_path
            .last()
            .map_or_else(String::new, ToString::to_string),
        Some(_) => found.map_or_else(String::new, |m| m.name.to_string()),
    };
    let mut signature = render_signature(&name, &parameters(db, view, member), kotlin);
    signature.variadic = decl.member(db, member.index).is_some_and(|m| {
        m.modifiers.contains(vlie_def::Modifiers::VARARG)
            || match &m.kind {
                MemberDeclKind::Method { params, .. }
                | MemberDeclKind::Constructor { params, .. } => params.iter().any(|p| p.is_vararg),
                _ => false,
            }
    });
    signature.documentation =
        crate::hover::source_documentation(db, &symbol).map(|doc| doc.to_string());
    signature
}

fn render_signature(
    name: &str,
    params: &[(Option<String>, vlie_def::TypeRef)],
    kotlin: bool,
) -> Signature {
    let mut label = format!("{name}(");
    let mut places = Vec::new();
    let mut variadic = false;
    for (i, (param_name, ty)) in params.iter().enumerate() {
        if i > 0 {
            label.push_str(", ");
        }
        let text = param_text(param_name.as_deref(), ty, kotlin);
        let start = label.len() as u32;
        label.push_str(&text);
        places.push((start, label.len() as u32));
        variadic |= text.contains("...") || text.starts_with("vararg ");
    }
    label.push(')');
    Signature {
        label,
        parameters: places,
        variadic,
        documentation: None,
    }
}

#[cfg(test)]
mod tests {
    use vlie_salsa::TestDb;

    use super::*;

    fn at(text: &str, needle: &str) -> TextSize {
        TextSize::from((text.find(needle).unwrap() + needle.len()) as u32)
    }

    /// The labels of the signature help at `needle`'s end in `text`, over the
    /// nameless jar, beside a source archive when `source` is given.
    fn nameless_labels(text: &str, needle: &str, source: Option<&str>) -> Vec<String> {
        let (db, file, _dir) = crate::test_jar::nameless_box(text, source);
        let help = signature_help(db.db(), file, at(text, needle)).unwrap();
        let mut labels: Vec<String> = help.signatures.into_iter().map(|s| s.label).collect();
        labels.sort();
        labels
    }

    /// REQ-8706: signature help names a library method's or constructor's
    /// parameters from the class's source archive, and shows their types
    /// where it has none, never `argN`.
    #[test]
    fn a_library_signature_shows_source_names_or_else_types() {
        let method = "import p.Box;\nclass U { void f(Box box) { box.put(\"k\", 1); } }";
        let constructor = "import p.Box;\nclass U { void f() { new Box(\"a\", 1); } }";
        assert_eq!(
            nameless_labels(method, "box.put(", None),
            ["put(String, int)"]
        );
        assert_eq!(
            nameless_labels(constructor, "new Box(", None),
            ["Box(String, int)"]
        );
        let source = Some(crate::test_jar::BOX_SOURCE);
        assert_eq!(
            nameless_labels(method, "box.put(", source),
            ["put(String key, int count)"]
        );
        assert_eq!(
            nameless_labels(constructor, "new Box(", source),
            ["Box(String label, int size)"]
        );
    }

    #[test]
    fn early_signatures_use_source_overloads_and_named_arguments() {
        use vlie_salsa::AvailabilityLevel::*;
        for (language, source, caller, needle, index) in [
            (
                Language::Java,
                "class Pair { Pair(int a) {} Pair(int a, int b) {} }",
                "class Use { Pair f() { return new Pair(1, 2); } }",
                "Pair(1, ",
                1,
            ),
            (
                Language::Java,
                "class Pair<T> { Pair(int a, int b) {} }",
                "class Use { Pair<Integer> f() { return new Pair<Integer>(1, 2); } }",
                "Pair<Integer>(1, ",
                0,
            ),
            (
                Language::Kotlin,
                "fun pair(a: Int, b: Int) {}",
                "fun f() { pair(b = 2, a = 1) }",
                "pair(b = ",
                0,
            ),
        ] {
            for same_file in [true, false] {
                let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
                let mut db = TestDb::with_logs_at(logs.clone(), Lexical);
                let text = if same_file {
                    format!("{source}\n{caller}")
                } else {
                    db.add_file_lang(source, language);
                    caller.to_owned()
                };
                let file = db.add_file_lang(&text, language).0;
                db.seal_workspace();
                let help = |db: &TestDb| signature_help(db.db(), file, at(&text, needle));
                assert!(help(&db).is_none());
                *logs.lock() = Some(Vec::new());
                db.set_availability(OpenFilesParsed);
                assert_eq!(help(&db).is_some(), same_file, "{text}");
                db.set_availability(FullyParsed);
                let found = help(&db).unwrap();
                assert_eq!((found.active_signature, found.active_parameter), (index, 1));
                let queries = logs.lock().take().unwrap().join("");
                assert!(!queries.contains("inference("), "{queries}");
            }
        }
    }

    /// REQ-1369, REQ-8777: before inference a qualified call lists the
    /// overloads of the class its qualifier names, never a same-named
    /// method of the class around the call, an unqualified one those of the
    /// classes around it, and the overload whose arity is exact is active
    /// whatever the order they are declared in, at both levels before
    /// `FullSemantic`, in Java and Kotlin.
    #[test]
    fn early_signatures_list_the_callee_overloads_and_rank_exact_arity() {
        use vlie_salsa::AvailabilityLevel::*;
        let java_lib = "class Lib { static void f(int n) {} }";
        let kotlin_lib = "object Lib { fun f(n: Int) {} }";
        // (language, the file declaring the callee, the caller, the call,
        // the expected labels and active signature)
        let cases = [
            (
                Language::Java,
                java_lib,
                "class Use { void f(String s) {} void g() { Lib.f(1); } }",
                "Lib.f(",
                vec!["f(int n)"],
                0,
            ),
            (
                Language::Kotlin,
                kotlin_lib,
                "class Use { fun f(s: String) {}\n fun g() { Lib.f(1) } }",
                "Lib.f(",
                vec!["f(n: Int)"],
                0,
            ),
            (
                Language::Java,
                "",
                "class A { void f(int a, int b) {} void f(int a) {} void g() { f(1); } }",
                "f(1",
                vec!["f(int a, int b)", "f(int a)"],
                1,
            ),
            (
                Language::Kotlin,
                "",
                "class A { fun f(a: Int, b: Int) {}\n fun f(a: Int) {}\n fun g() { f(1) } }",
                "f(1",
                vec!["f(a: Int, b: Int)", "f(a: Int)"],
                1,
            ),
            (
                Language::Java,
                "",
                "class Other { void f(int a) {} }\nclass A { void g() { f(1); } }",
                "f(1",
                vec![],
                0,
            ),
        ];
        for (language, declaring, caller, needle, labels, active) in cases {
            for same_file in [true, false] {
                if declaring.is_empty() && !same_file {
                    continue;
                }
                for level in [OpenFilesParsed, FullyParsed] {
                    let logs = std::sync::Arc::new(parking_lot::Mutex::new(None));
                    let mut db = TestDb::with_logs_at(logs.clone(), level);
                    let text = if same_file {
                        format!("{declaring}\n{caller}")
                    } else {
                        db.add_file_lang(declaring, language);
                        caller.to_owned()
                    };
                    let file = db.add_file_lang(&text, language).0;
                    db.seal_workspace();
                    *logs.lock() = Some(Vec::new());
                    let help = signature_help(db.db(), file, at(&text, needle));
                    let queries = logs.lock().take().unwrap().join("");
                    assert!(!queries.contains("inference("), "{queries}");
                    // Another file's class is found from `FullyParsed` on.
                    let expected = if same_file || level == FullyParsed {
                        labels.clone()
                    } else {
                        Vec::new()
                    };
                    let found: Vec<String> = help
                        .iter()
                        .flat_map(|h| h.signatures.iter().map(|s| s.label.clone()))
                        .collect();
                    assert_eq!(found, expected, "{level:?}: {text}");
                    if let Some(help) = help {
                        assert_eq!(help.active_signature, active, "{level:?}: {text}");
                    }
                }
            }
        }
    }

    /// A file two compilations compile has a view in each one's module.
    /// Before inference its overloads still come once each, not once a
    /// view, in Java and Kotlin.
    #[test]
    fn a_file_two_modules_compile_gives_each_overload_once() {
        use std::collections::BTreeMap;

        use smol_str::SmolStr;

        for (language, path, source, caller, needle, labels) in [
            (
                Language::Java,
                "shared/Pair.java",
                "class Pair { Pair(int a) {} Pair(int a, int b) {} }",
                "class Use { Pair f() { return new Pair(1, 2); } }",
                "Pair(1, ",
                ["Pair(int a)", "Pair(int a, int b)"],
            ),
            (
                Language::Kotlin,
                "shared/pair.kt",
                "fun pair(a: Int) {}\nfun pair(a: Int, b: Int) {}",
                "fun f() { pair(1, 2) }",
                "pair(1, ",
                ["pair(a: Int)", "pair(a: Int, b: Int)"],
            ),
        ] {
            let mut db = TestDb::at_availability(vlie_salsa::AvailabilityLevel::FullyParsed);
            let first = db.add_file_at(path, source, language).1;
            let (file, user) = db.add_file_lang(caller, language);
            let second = db.add_file_at(path, source, language).1;
            db.seal_workspace();
            // The user's module sits between the two views' modules, so the
            // views aren't neighbors in the declaring files.
            let by_file = BTreeMap::from([
                (first, SmolStr::new("a")),
                (user, SmolStr::new("b")),
                (second, SmolStr::new("c")),
            ]);
            let assignments = vlie_salsa::ModuleAssignments::new(db.db(), by_file, BTreeMap::new());
            db.db_mut().set_module_assignments(assignments);
            let help = signature_help(db.db(), file, at(caller, needle)).unwrap();
            let found: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
            assert_eq!(found, labels, "{path}");
        }
    }

    /// An extension of a common file comes once to a call from a source set
    /// that refines the common one and so reads the file as well.
    #[test]
    fn an_extension_of_a_common_file_comes_once_to_a_refining_source_set() {
        use std::collections::BTreeMap;

        use smol_str::SmolStr;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations};

        let source = "package p\nfun Box.pad(a: Int) {}\nfun Box.pad(a: Int, b: Int) {}";
        let caller = "package p\nfun f(box: Box) { box.pad(1, 2) }";
        let mut db = TestDb::new();
        let class = db
            .add_file_at("lib/Box.kt", "package p\nclass Box", Language::Kotlin)
            .1;
        let common = db.add_file_at("common/pad.kt", source, Language::Kotlin).1;
        let platform = db.add_file_at("common/pad.kt", source, Language::Kotlin).1;
        let (file, user) = db.add_file_lang(caller, Language::Kotlin);
        db.seal_workspace();
        let id = |name: &str| CompilationId {
            module: SmolStr::new(":app"),
            name: name.into(),
        };
        let common_set = Compilation {
            depends_on: vec![id("lib")],
            ..Compilation::default()
        };
        let refining = Compilation {
            kmp_depends_on: vec![id("commonMain")],
            ..Compilation::default()
        };
        let by_file = BTreeMap::from([
            (class, id("lib")),
            (common, id("commonMain")),
            (platform, id("jvmMain")),
            (user, id("jvmMain")),
        ]);
        let compilations = BTreeMap::from([
            (id("lib"), Compilation::default()),
            (id("commonMain"), common_set),
            (id("jvmMain"), refining),
        ]);
        let table = FileCompilations::new(db.db(), by_file, compilations);
        db.db_mut().set_file_compilations(table);
        let help = signature_help(db.db(), file, at(caller, "pad(1, ")).unwrap();
        let found: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(found, ["pad(a: Int)", "pad(a: Int, b: Int)"]);
    }

    /// BUG-0928: a Kotlin named argument marks the parameter it names
    /// (REQ-8777).
    #[test]
    fn a_named_argument_marks_the_parameter_it_names() {
        let text = "fun greet(greeting: String, name: String, times: Int) {}\n\
                    fun f() { greet(\"hi\", times = 2, name = \"x\") }";
        let mut db = TestDb::new();
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(text, "times = ")).unwrap();
        assert_eq!(help.active_parameter, 2);
        let help = signature_help(db.db(), file, at(text, "name = ")).unwrap();
        assert_eq!(help.active_parameter, 1);
        let help = signature_help(db.db(), file, at(text, "greet(\"h")).unwrap();
        assert_eq!(help.active_parameter, 0);
    }

    #[test]
    fn the_innermost_call_and_the_argument_at_the_cursor_are_active() {
        let text = "class A { int pick(int a) { return a; } int pick(int a, int b) { return b; } \
                    int wrap(int x) { return x; } int f() { return wrap(pick(1, 2)); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(text, "pick(1, ")).unwrap();
        let labels: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["pick(int a)", "pick(int a, int b)"]);
        assert_eq!((help.active_signature, help.active_parameter), (1, 1));
        let (start, end) = help.signatures[1].parameters[1];
        assert_eq!(
            &help.signatures[1].label[start as usize..end as usize],
            "int b"
        );

        let outer = signature_help(db.db(), file, at(text, "return wrap(")).unwrap();
        assert_eq!(outer.signatures[0].label, "wrap(int x)");
    }

    #[test]
    fn a_constructor_call_lists_the_constructors() {
        let text =
            "class P { P(int x) {} P(int x, int y) {} }\nclass A { P f() { return new P(1, 2); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(text, "new P(")).unwrap();
        let labels: Vec<&str> = help.signatures.iter().map(|s| s.label.as_str()).collect();
        assert_eq!(labels, ["P(int x)", "P(int x, int y)"]);
        assert_eq!(help.active_signature, 1);
    }

    /// #757: of two constructors with one parameter each, the active one is
    /// the one inference chose for the argument, not the first that takes
    /// one argument.
    #[test]
    fn a_constructor_call_marks_the_constructor_inference_chose() {
        let text =
            "class P { P(int x) {} P(String s) {} }\nclass A { P f() { return new P(\"a\"); } }";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();
        let help = signature_help(db.db(), file, at(text, "new P(")).unwrap();
        assert_eq!(help.signatures[help.active_signature].label, "P(String s)");
    }

    #[test]
    fn documented_overloads_carry_their_commonmark_documentation() {
        for (language, text, needle, expected) in [
            (
                Language::Java,
                "class A {\n  /** Adds {@code a}. */\n  int add(int a) { return a; }\n  /// Adds **both**.\n  int add(int a, int b) { return a; }\n  int f() { return add(1, 2); }\n}\n",
                "add(1, ",
                ["Adds `a`.", "Adds **both**."],
            ),
            (
                Language::Kotlin,
                "/** Adds [a]. */\nfun add(a: Int): Int = a\n/**\n * Adds both.\n */\nfun add(a: Int, b: Int): Int = a\nfun f() = add(1, 2)\n",
                "add(1, ",
                ["Adds [a].", "Adds both."],
            ),
        ] {
            let mut db = TestDb::new();
            let file = db.add_file_lang(text, language).0;
            db.seal_workspace();
            let help = signature_help(db.db(), file, at(text, needle)).unwrap();
            let docs: Vec<_> = help
                .signatures
                .iter()
                .map(|signature| signature.documentation.as_deref())
                .collect();
            assert_eq!(docs.len(), 2, "{language:?}: {docs:?}");
            for expected in expected {
                assert!(docs.contains(&Some(expected)), "{language:?}: {docs:?}");
            }
        }
    }
}
