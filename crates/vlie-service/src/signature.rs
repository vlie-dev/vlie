// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Signature help (SPC-0310): the overloads of the call around the cursor
//! and the parameter the cursor is at.

use rowan::TextSize;
use vlie_common::{Language, SyntaxKind};
use vlie_def::{MemberDeclKind, TypeRef};
use vlie_hir::{DefKind, MemberId};
use vlie_parser::SyntaxNode;
use vlie_salsa::{AvailabilityLevel, Db, SourceFile};

use crate::access::Access;
use crate::navigation::type_decl;
use crate::render::{TypeArguments, declaration_text, instantiated_text, parameters};

pub(crate) use candidates::{Call, call_member, call_resolution};

mod candidates;
mod instantiate;
mod source;
mod top_level;

pub(crate) use instantiate::{class_arguments_of, declared_type};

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
    let call = call_of(&arguments)?;
    let arguments = Arguments::of(arguments, offset);
    if level < AvailabilityLevel::FullSemantic {
        return source::source_help(db, file, &arguments, level);
    }
    let access = Access::at(db, file, &root, call.text_range().start());
    let view = access.view;
    let (resolved, overloads, instantiation) = match call_resolution(&access, call.text_range())? {
        Call::Members(found) => (found.resolved, found.overloads, found.instantiation),
        Call::DefaultConstructor(owner) => {
            let name = owner.fqn_ref(db).class_path.last()?.as_str();
            let mut signature = render_signature(name, &[], true, &TypeArguments::default());
            signature.documentation = crate::hover::source_documentation(db, &DefKind::Type(owner))
                .map(|doc| doc.to_string());
            return Some(SignatureHelp {
                signatures: vec![signature],
                active_signature: 0,
                active_parameter: arguments.active,
            });
        }
    };
    if overloads.is_empty() {
        return None;
    }
    let kotlin = file.language(db) != Language::Java;
    let signatures: Vec<Signature> = overloads
        .iter()
        .map(|&m| {
            let chosen = resolved == Some(m);
            let arguments = instantiation.arguments(db, view, m, chosen, kotlin);
            signature(db, view, m, kotlin, &arguments)
        })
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
            call_parameters(db, view, overloads[active_signature], kotlin)
                .1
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

/// The call `arguments` belongs to. A Kotlin lambda written after the
/// parentheses belongs to the node around the list's own.
pub(crate) fn call_of(arguments: &SyntaxNode) -> Option<SyntaxNode> {
    let call = arguments.parent()?;
    let outer = call.parent().filter(|outer| {
        outer.kind() == SyntaxKind::KT_CALL_EXPR
            && outer.first_child().as_ref() == Some(&call)
            && outer
                .children()
                .any(|child| child.kind() == SyntaxKind::KT_LAMBDA_EXPR)
    });
    Some(outer.unwrap_or(call))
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

/// The name and the parameters of `member` as a call in Kotlin or in Java
/// writes them. A Kotlin caller reads a compiled Kotlin declaration's from its
/// metadata, because its JVM method can have another name and takes an
/// extension's receiver and a suspending function's continuation too. The
/// name is `None` where it is the member's own.
pub(crate) fn call_parameters<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
) -> (Option<String>, Vec<(Option<String>, TypeRef)>) {
    if kotlin {
        let decl = type_decl(db, view, member.owner);
        if let Some(types) = decl.kotlin_value_parameters(member.index)
            && let Some(names) = decl.kotlin_value_parameter_names(member.index)
        {
            let function = decl.kotlin_member(member.index).and_then(|m| m.function());
            return (
                function.map(|f| f.name.to_string()),
                names.into_iter().map(Some).zip(types).collect(),
            );
        }
    }
    (None, parameters(db, view, member))
}

fn signature<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    member: MemberId<'db>,
    kotlin: bool,
    arguments: &TypeArguments,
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
    let (declared, params) = call_parameters(db, view, member, kotlin);
    let render_full = match member.owner.origin(db) {
        vlie_salsa::DeclOrigin::Bytecode => true,
        vlie_salsa::DeclOrigin::Source(file) => db
            .lookup_file(file)
            .is_some_and(|file| (file.language(db) != Language::Java) != kotlin),
        _ => false,
    };
    let mut signature = if render_full {
        crate::render::member_signature(db, view, member, kotlin, arguments).unwrap_or_else(|| {
            render_signature(
                declared.as_deref().unwrap_or(&name),
                &params,
                kotlin,
                arguments,
            )
        })
    } else {
        render_signature(
            declared.as_deref().unwrap_or(&name),
            &params,
            kotlin,
            arguments,
        )
    };
    if !render_full {
        signature.variadic = decl.member(db, member.index).is_some_and(|m| {
            m.modifiers.contains(vlie_def::Modifiers::VARARG)
                || match &m.kind {
                    MemberDeclKind::Method { params, .. }
                    | MemberDeclKind::Constructor { params, .. } => {
                        params.iter().any(|p| p.is_vararg)
                    }
                    _ => false,
                }
        });
    }
    signature.documentation =
        crate::hover::source_documentation(db, &crate::symbol::declared_symbol(db, view, &symbol))
            .map(|doc| doc.to_string())
            .or_else(|| crate::library::library_documentation(db, view, &symbol));
    signature
}

fn render_signature(
    name: &str,
    params: &[(Option<String>, TypeRef)],
    kotlin: bool,
    arguments: &TypeArguments,
) -> Signature {
    crate::render::callable(
        name,
        params.iter().map(|(name, ty)| {
            declaration_text(
                name.as_deref(),
                instantiated_text(ty, kotlin, arguments),
                kotlin,
            )
        }),
        "",
        false,
    )
}

#[cfg(test)]
mod tests;
