// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! J02008 — DuplicateModifier
//! J02009 — ConflictingModifiers
//! J02010 — ModifierNotAllowed
//! J02011 — ModifierOnLocalVariable

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax_kind::SyntaxKind;

use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::SyntaxNode;

fn is_java_modifier(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::PUBLIC_KW
            | SyntaxKind::PRIVATE_KW
            | SyntaxKind::PROTECTED_KW
            | SyntaxKind::STATIC_KW
            | SyntaxKind::ABSTRACT_KW
            | SyntaxKind::FINAL_KW
            | SyntaxKind::NATIVE_KW
            | SyntaxKind::SYNCHRONIZED_KW
            | SyntaxKind::TRANSIENT_KW
            | SyntaxKind::VOLATILE_KW
            | SyntaxKind::STRICTFP_KW
    )
}

fn modifier_tokens(node: &SyntaxNode) -> Vec<(SyntaxKind, rowan::TextRange)> {
    node.children_with_tokens()
        .filter_map(|e| {
            let kind = e.kind();
            if is_java_modifier(kind) {
                Some((kind, e.text_range()))
            } else {
                None
            }
        })
        .collect()
}

fn modifier_bit(kind: SyntaxKind) -> Option<u16> {
    let bit = match kind {
        SyntaxKind::PUBLIC_KW => 0,
        SyntaxKind::PRIVATE_KW => 1,
        SyntaxKind::PROTECTED_KW => 2,
        SyntaxKind::STATIC_KW => 3,
        SyntaxKind::ABSTRACT_KW => 4,
        SyntaxKind::FINAL_KW => 5,
        SyntaxKind::NATIVE_KW => 6,
        SyntaxKind::SYNCHRONIZED_KW => 7,
        SyntaxKind::TRANSIENT_KW => 8,
        SyntaxKind::VOLATILE_KW => 9,
        SyntaxKind::STRICTFP_KW => 10,
        _ => return None,
    };
    Some(1 << bit)
}

fn parent_decl_kind(node: &SyntaxNode) -> Option<SyntaxKind> {
    let modifier_list_parent = node.parent()?;
    // MODIFIER_LIST is always a child of the declaration it modifies
    Some(modifier_list_parent.kind())
}

/// Where javac reports a modifier that `decl` can't take or a combination
/// of its modifiers: at the declaration's position, the name of a field's
/// first variable, of a method or constructor or of a catch parameter, a
/// type pattern's type, the `_` of an unnamed pattern, the keyword
/// that introduces a type declaration, or `None` for another declaration,
/// such as a record pattern, which keeps the modifier's own position.
///
/// javac keeps one error per position, so the error it reports there hides
/// another reported at the same name, such as a blank `final` field the
/// default constructor leaves unassigned.
fn javac_flags_position(decl: &SyntaxNode) -> Option<rowan::TextSize> {
    let named = match decl.kind() {
        SyntaxKind::FIELD_DECL => decl
            .children()
            .find(|c| c.kind() == SyntaxKind::DECLARATOR)?,
        SyntaxKind::METHOD_DECL | SyntaxKind::CONSTRUCTOR_DECL | SyntaxKind::CATCH_CLAUSE => {
            decl.clone()
        }
        // javac reports a type pattern at its type.
        SyntaxKind::TYPE_PATTERN => {
            return decl
                .children()
                .find(|c| !matches!(c.kind(), SyntaxKind::MODIFIER_LIST | SyntaxKind::NAME))
                .and_then(|ty| first_significant_token_start(&ty));
        }
        SyntaxKind::UNNAMED_PATTERN => {
            return decl
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .map(|t| t.text_range().start());
        }
        // javac reports a type declaration at the keyword that introduces
        // it, `interface` for an annotation interface.
        SyntaxKind::CLASS_DECL
        | SyntaxKind::INTERFACE_DECL
        | SyntaxKind::ENUM_DECL
        | SyntaxKind::RECORD_DECL
        | SyntaxKind::ANNOTATION_DECL => {
            return decl
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| match t.kind() {
                    SyntaxKind::CLASS_KW | SyntaxKind::INTERFACE_KW | SyntaxKind::ENUM_KW => true,
                    SyntaxKind::IDENT => t.text() == "record",
                    _ => false,
                })
                .map(|t| t.text_range().start());
        }
        // javac reports a module declaration at its `module` word.
        SyntaxKind::MODULE_DECL => {
            return decl
                .children_with_tokens()
                .filter_map(|e| e.into_token())
                .find(|t| t.kind() == SyntaxKind::IDENT && t.text() == "module")
                .map(|t| t.text_range().start());
        }
        _ => return None,
    };
    let name = named.children().find(|c| c.kind() == SyntaxKind::NAME)?;
    first_significant_token_start(&name)
}

/// The start of `node`'s first significant token: the tree attaches leading
/// trivia to the node, so that token is where javac points.
fn first_significant_token_start(node: &SyntaxNode) -> Option<rowan::TextSize> {
    node.descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| !t.kind().is_trivia())
        .map(|t| t.text_range().start())
}

pub(super) struct ModifierListCheck;

impl SyntaxCheck for ModifierListCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JDuplicateModifier,
            DiagnosticKind::JModifierNotAllowed,
            DiagnosticKind::JConflictingModifiers,
            DiagnosticKind::JAbstractNative,
            DiagnosticKind::JAbstractSynchronized,
            DiagnosticKind::JAbstractStrictfp,
        ]
    }

    fn name(&self) -> &'static str {
        "ModifierList"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::MODIFIER_LIST {
            return;
        }

        let parent = parent_decl_kind(node);
        let decl = node.parent();
        let flags_position = decl.as_ref().and_then(javac_flags_position);
        let at_flags_position = |d: Diagnostic| match flags_position {
            Some(offset) => d.with_reported_at(offset),
            None => d,
        };
        let mut seen = 0u16;
        let mut first_tokens = Vec::new();
        let mut conflict = None;

        repeated_contextual_modifiers(node, out);
        for child in node.children_with_tokens() {
            let kind = child.kind();
            let Some(bit) = modifier_bit(kind) else {
                continue;
            };
            let range = child.text_range();
            if seen & bit != 0 {
                out.push(Diagnostic::new(DiagnosticKind::JDuplicateModifier, range));
            } else {
                // A combination is illegal in either order of writing.
                for &(existing, _) in &first_tokens {
                    if conflict.is_none()
                        && let Some(kind) = conflict_kind(existing, kind, parent)
                            .or_else(|| conflict_kind(kind, existing, parent))
                    {
                        conflict = Some((kind, range));
                    }
                }
                seen |= bit;
                first_tokens.push((kind, range));
            }
            // A block statement that starts with `static` is the syntax error
            // the parser reports there (J01028, JLS 14.3), one fault.
            let starts_block_statement = kind == SyntaxKind::STATIC_KW
                && decl.as_ref().is_some_and(|d| {
                    matches!(
                        d.kind(),
                        SyntaxKind::CLASS_DECL
                            | SyntaxKind::INTERFACE_DECL
                            | SyntaxKind::ENUM_DECL
                            | SyntaxKind::RECORD_DECL
                            | SyntaxKind::ANNOTATION_DECL
                    ) && declaration_context(d) == DeclContext::Local
                        && first_significant_token_start(d) == Some(range.start())
                });
            if !starts_block_statement
                && decl
                    .as_ref()
                    .is_some_and(|decl| modifier_not_allowed_on(kind, decl))
            {
                // An interface is implicitly `abstract` (JLS 9.1.1.1), so javac
                // reports `final` on one as the illegal combination, not as a
                // modifier the declaration can't take.
                let implicitly_abstract_final = kind == SyntaxKind::FINAL_KW
                    && decl.as_ref().is_some_and(|d| {
                        matches!(
                            d.kind(),
                            SyntaxKind::INTERFACE_DECL | SyntaxKind::ANNOTATION_DECL
                        )
                    });
                // A member type of an interface is implicitly `public` (JLS
                // 9.5), so `private` or `protected` on one is the illegal
                // combination too.
                let implicitly_public_member_type =
                    matches!(kind, SyntaxKind::PRIVATE_KW | SyntaxKind::PROTECTED_KW)
                        && decl.as_ref().is_some_and(|d| {
                            matches!(
                                d.kind(),
                                SyntaxKind::CLASS_DECL
                                    | SyntaxKind::INTERFACE_DECL
                                    | SyntaxKind::ENUM_DECL
                                    | SyntaxKind::RECORD_DECL
                                    | SyntaxKind::ANNOTATION_DECL
                            ) && matches!(
                                declaration_context(d),
                                DeclContext::InterfaceMember | DeclContext::AnnotationMember
                            )
                        });
                let code = if implicitly_abstract_final || implicitly_public_member_type {
                    DiagnosticKind::JConflictingModifiers
                } else {
                    DiagnosticKind::JModifierNotAllowed
                };
                out.push(at_flags_position(Diagnostic::new(code, range)));
            }
        }

        if conflict.is_none() {
            conflict = contextual_conflict(node, parent);
        }
        if let Some((kind, range)) = conflict {
            out.push(at_flags_position(Diagnostic::new(kind, range)));
        }
    }
}

/// A `strictfp` a declaration may carry, which has no effect from Java 17 on,
/// where every floating-point expression is strict (JLS 15.4). javac warns
/// in its `strictfp` category at every release; the category is on by
/// default only from release 17, which the layer that enables checks decides
/// from the compilation's `-Xlint` options and release
/// (`vlie_salsa::check_enabled`, ADR-0670).
pub(super) struct RedundantStrictfp;

impl SyntaxCheck for RedundantStrictfp {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JRedundantStrictfp]
    }

    fn name(&self) -> &'static str {
        "RedundantStrictfp"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::MODIFIER_LIST {
            return;
        }
        vlie_runtime::counters::record_check(DiagnosticKind::JRedundantStrictfp);
        let has_strictfp = node
            .children_with_tokens()
            .any(|e| e.kind() == SyntaxKind::STRICTFP_KW);
        if has_strictfp
            && let Some(decl) = node.parent()
            && !modifier_not_allowed_on(SyntaxKind::STRICTFP_KW, &decl)
            && let Some(at) = declaration_anchor(&decl)
        {
            out.push(Diagnostic::new(DiagnosticKind::JRedundantStrictfp, at));
        }
    }
}

/// Where javac anchors a warning about a declaration: a method's name, or
/// the keyword that introduces a type declaration (`record` included).
pub(super) fn declaration_anchor(decl: &SyntaxNode) -> Option<rowan::TextRange> {
    decl.children_with_tokens().find_map(|e| match e {
        rowan::NodeOrToken::Token(t) => matches!(
            t.kind(),
            SyntaxKind::CLASS_KW
                | SyntaxKind::INTERFACE_KW
                | SyntaxKind::ENUM_KW
                | SyntaxKind::IDENT
        )
        .then(|| t.text_range()),
        rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::NAME => name_ident(&n),
        rowan::NodeOrToken::Node(_) => None,
    })
}

/// The identifier a `NAME` node holds.
pub(super) fn name_ident(name: &SyntaxNode) -> Option<rowan::TextRange> {
    name.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
        .map(|t| t.text_range())
}

/// The illegal combinations the keyword pairs of [`conflict_kind`] can't
/// see, because `default` is no member modifier there and `sealed` and
/// `non-sealed` are contextual words (JLS 8.1.1.2, 9.4): a `default` method
/// that is also `static`, `private` or `abstract`, a class that is `final`
/// and `sealed` or `non-sealed`, or both.
fn contextual_conflict(
    node: &SyntaxNode,
    parent: Option<SyntaxKind>,
) -> Option<(DiagnosticKind, rowan::TextRange)> {
    use SyntaxKind::*;
    let tokens: Vec<_> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();
    let has = |kind: SyntaxKind| {
        tokens
            .iter()
            .find(|t| t.kind() == kind)
            .map(|t| t.text_range())
    };
    let word = |text: &str| {
        tokens
            .iter()
            .enumerate()
            .find(|(i, t)| {
                t.kind() == IDENT
                    && t.text() == text
                    && !(text == "sealed" && *i >= 2 && tokens[i - 1].kind() == MINUS)
            })
            .map(|(_, t)| t.text_range())
    };
    let non_sealed = tokens.windows(3).find_map(|w| {
        (w[0].text() == "non" && w[1].kind() == MINUS && w[2].text() == "sealed")
            .then(|| w[0].text_range().cover(w[2].text_range()))
            .filter(|written| written.len() == rowan::TextSize::of("non-sealed"))
    });
    let later =
        |a: rowan::TextRange, b: rowan::TextRange| if a.start() > b.start() { a } else { b };
    let conflicting = |range| Some((DiagnosticKind::JConflictingModifiers, range));
    if parent == Some(METHOD_DECL)
        && let Some(default) = has(DEFAULT_KW)
    {
        for other in [STATIC_KW, PRIVATE_KW, ABSTRACT_KW] {
            if let Some(range) = has(other) {
                return conflicting(later(default, range));
            }
        }
    }
    if matches!(parent, Some(CLASS_DECL | INTERFACE_DECL)) {
        let sealed = word("sealed");
        if let Some(final_kw) = has(FINAL_KW)
            && let Some(range) = sealed.or(non_sealed)
        {
            return conflicting(later(final_kw, range));
        }
        if let (Some(sealed), Some(non_sealed)) = (sealed, non_sealed) {
            return conflicting(later(sealed, non_sealed));
        }
    }
    None
}

/// `sealed` or `non-sealed` written twice (JLS 8.1.1), reported at the second
/// one's first token. Both words are identifiers, so no token kind tells them
/// apart.
fn repeated_contextual_modifiers(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let mut seen = [false; 2];
    let mut non = None;
    for token in node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| t.kind() == SyntaxKind::IDENT)
    {
        if token.text() == "non" {
            non = Some(token.text_range());
            continue;
        }
        let start = non.take();
        let range = start.map_or(token.text_range(), |start| start.cover(token.text_range()));
        if std::mem::replace(&mut seen[usize::from(start.is_some())], true) {
            out.push(Diagnostic::new(DiagnosticKind::JDuplicateModifier, range));
        }
    }
}

fn conflict_kind(
    a: SyntaxKind,
    b: SyntaxKind,
    parent: Option<SyntaxKind>,
) -> Option<DiagnosticKind> {
    use SyntaxKind::*;
    // `abstract static` and `abstract strictfp` are illegal only on methods
    // (JLS §8.4.3.1), not on class/interface declarations.
    let on_method = parent == Some(METHOD_DECL);
    let abstract_static_on_method =
        on_method && matches!((a, b), (ABSTRACT_KW, STATIC_KW) | (STATIC_KW, ABSTRACT_KW));
    match (a, b) {
        (PUBLIC_KW, PRIVATE_KW)
        | (PUBLIC_KW, PROTECTED_KW)
        | (PRIVATE_KW, PROTECTED_KW)
        | (ABSTRACT_KW, FINAL_KW)
        | (FINAL_KW, VOLATILE_KW) => Some(DiagnosticKind::JConflictingModifiers),
        // `abstract private` is only illegal on methods (JLS §8.4.3.1); inner classes
        // may be both abstract and private.
        (ABSTRACT_KW, PRIVATE_KW) if on_method => Some(DiagnosticKind::JConflictingModifiers),
        _ if abstract_static_on_method => Some(DiagnosticKind::JConflictingModifiers),
        (ABSTRACT_KW, NATIVE_KW) => Some(DiagnosticKind::JAbstractNative),
        (ABSTRACT_KW, SYNCHRONIZED_KW) => Some(DiagnosticKind::JAbstractSynchronized),
        (NATIVE_KW, STRICTFP_KW) if on_method => Some(DiagnosticKind::JConflictingModifiers),
        (ABSTRACT_KW, STRICTFP_KW) if on_method => Some(DiagnosticKind::JAbstractStrictfp),
        _ => None,
    }
}

/// Where a declaration sits, which with its kind decides the modifiers JLS 8
/// and 9 allow on it.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum DeclContext {
    TopLevel,
    ClassMember,
    EnumMember,
    InterfaceMember,
    AnnotationMember,
    Local,
}

pub(super) fn interface_method(decl: &SyntaxNode) -> bool {
    matches!(
        declaration_context(decl),
        DeclContext::InterfaceMember | DeclContext::AnnotationMember
    )
}

fn declaration_context(decl: &SyntaxNode) -> DeclContext {
    use SyntaxKind::*;
    let Some(parent) = decl.parent() else {
        return DeclContext::TopLevel;
    };
    match parent.kind() {
        SOURCE_FILE => DeclContext::TopLevel,
        ENUM_BODY => DeclContext::EnumMember,
        CLASS_BODY => match parent.parent().map(|p| p.kind()) {
            Some(INTERFACE_DECL) => DeclContext::InterfaceMember,
            Some(ANNOTATION_DECL) => DeclContext::AnnotationMember,
            Some(ENUM_DECL | ENUM_BODY) => DeclContext::EnumMember,
            _ => DeclContext::ClassMember,
        },
        _ => DeclContext::Local,
    }
}

/// The modifiers JLS 8 and 9 allow on a declaration of `kind` in `context`,
/// one row per declaration kind and context. A kind the table doesn't list,
/// such as a local variable, whose own check reports it, allows every
/// modifier here.
fn allowed_modifiers(kind: SyntaxKind, context: DeclContext) -> Option<&'static [SyntaxKind]> {
    use DeclContext::*;
    use SyntaxKind::*;
    const MEMBER_ACCESS: [SyntaxKind; 3] = [PUBLIC_KW, PROTECTED_KW, PRIVATE_KW];
    let allowed: &'static [SyntaxKind] = match (kind, context) {
        // JLS 7.7: a module declaration takes annotations and no other modifier.
        (MODULE_DECL, _) => &[],
        // JLS 8.1.1, 8.5.1, 9.5, 14.3.
        (CLASS_DECL, TopLevel) => &[PUBLIC_KW, ABSTRACT_KW, FINAL_KW, STRICTFP_KW],
        (CLASS_DECL, ClassMember | EnumMember) => &[
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            ABSTRACT_KW,
            STATIC_KW,
            FINAL_KW,
            STRICTFP_KW,
        ],
        (CLASS_DECL, InterfaceMember | AnnotationMember) => {
            &[PUBLIC_KW, ABSTRACT_KW, STATIC_KW, FINAL_KW, STRICTFP_KW]
        }
        (CLASS_DECL, Local) => &[ABSTRACT_KW, FINAL_KW, STRICTFP_KW],
        // JLS 9.1.1, 8.5.1, 9.5, 14.3: an interface is never final.
        (INTERFACE_DECL | ANNOTATION_DECL, TopLevel) => &[PUBLIC_KW, ABSTRACT_KW, STRICTFP_KW],
        (INTERFACE_DECL | ANNOTATION_DECL, ClassMember | EnumMember) => &[
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            ABSTRACT_KW,
            STATIC_KW,
            STRICTFP_KW,
        ],
        (INTERFACE_DECL | ANNOTATION_DECL, InterfaceMember | AnnotationMember) => {
            &[PUBLIC_KW, ABSTRACT_KW, STATIC_KW, STRICTFP_KW]
        }
        (INTERFACE_DECL | ANNOTATION_DECL, Local) => &[ABSTRACT_KW, STRICTFP_KW],
        // JLS 8.9: an enum is never abstract or final.
        (ENUM_DECL, TopLevel) => &[PUBLIC_KW, STRICTFP_KW],
        (ENUM_DECL, ClassMember | EnumMember) => {
            &[PUBLIC_KW, PROTECTED_KW, PRIVATE_KW, STATIC_KW, STRICTFP_KW]
        }
        (ENUM_DECL, InterfaceMember | AnnotationMember) => &[PUBLIC_KW, STATIC_KW, STRICTFP_KW],
        (ENUM_DECL, Local) => &[STRICTFP_KW],
        // JLS 8.10: a record is never abstract.
        (RECORD_DECL, TopLevel) => &[PUBLIC_KW, FINAL_KW, STRICTFP_KW],
        (RECORD_DECL, ClassMember | EnumMember) => &[
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            STATIC_KW,
            FINAL_KW,
            STRICTFP_KW,
        ],
        (RECORD_DECL, InterfaceMember | AnnotationMember) => {
            &[PUBLIC_KW, STATIC_KW, FINAL_KW, STRICTFP_KW]
        }
        (RECORD_DECL, Local) => &[FINAL_KW, STRICTFP_KW],
        // JLS 8.4.3, 9.4, 9.6.1.
        (METHOD_DECL, ClassMember | EnumMember | TopLevel | Local) => &[
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            ABSTRACT_KW,
            STATIC_KW,
            FINAL_KW,
            SYNCHRONIZED_KW,
            NATIVE_KW,
            STRICTFP_KW,
        ],
        (METHOD_DECL, InterfaceMember) => {
            &[PUBLIC_KW, PRIVATE_KW, ABSTRACT_KW, STATIC_KW, STRICTFP_KW]
        }
        (METHOD_DECL, AnnotationMember) => &[PUBLIC_KW, ABSTRACT_KW],
        // JLS 8.8.3, 8.9.2: an enum constructor is only ever private.
        (CONSTRUCTOR_DECL, EnumMember) => &[PRIVATE_KW],
        (CONSTRUCTOR_DECL, _) => &MEMBER_ACCESS,
        // JLS 8.3.1, 9.3.
        (FIELD_DECL, InterfaceMember | AnnotationMember) => &[PUBLIC_KW, STATIC_KW, FINAL_KW],
        (FIELD_DECL, _) => &[
            PUBLIC_KW,
            PROTECTED_KW,
            PRIVATE_KW,
            STATIC_KW,
            FINAL_KW,
            TRANSIENT_KW,
            VOLATILE_KW,
        ],
        // JLS 8.4.1, 8.10.1.
        (PARAM, _) => &[FINAL_KW],
        (RECORD_COMPONENT, _) => &[],
        // JLS 14.30.1: a type pattern declares a local variable, which takes
        // only `final` (JLS 14.4), and a record pattern declares none. javac
        // treats an unnamed pattern's modifiers as a local variable's.
        (TYPE_PATTERN | UNNAMED_PATTERN, _) => &[FINAL_KW],
        (RECORD_PATTERN, _) => &[],
        _ => return None,
    };
    Some(allowed)
}

/// Whether `modifier` is one the table forbids on the declaration `decl`.
fn modifier_not_allowed_on(modifier: SyntaxKind, decl: &SyntaxNode) -> bool {
    allowed_modifiers(decl.kind(), declaration_context(decl))
        .is_some_and(|allowed| !allowed.contains(&modifier))
}

/// J02016 for a body on an interface method that is neither `default`,
/// `static` nor `private` (JLS 9.4.3), which is implicitly abstract
/// (BUG-0205).
pub(super) struct InterfaceMethodBodyCheck;

impl SyntaxCheck for InterfaceMethodBodyCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JIllegalMethodBody]
    }

    fn name(&self) -> &'static str {
        "InterfaceMethodBody"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::METHOD_DECL
            || declaration_context(node) != DeclContext::InterfaceMember
        {
            return;
        }
        let Some(body) = node.children().find(|c| c.kind() == SyntaxKind::BLOCK) else {
            return;
        };
        let concrete = node
            .children()
            .find(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
            .is_some_and(|ml| {
                ml.children_with_tokens().any(|t| {
                    matches!(
                        t.kind(),
                        SyntaxKind::DEFAULT_KW | SyntaxKind::STATIC_KW | SyntaxKind::PRIVATE_KW
                    )
                })
            });
        if !concrete {
            out.push(Diagnostic::new(
                DiagnosticKind::JIllegalMethodBody,
                body.text_range(),
            ));
        }
    }
}

pub(super) struct ModifierOnLocalVariable;

impl SyntaxCheck for ModifierOnLocalVariable {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JModifierOnLocalVariable]
    }

    fn name(&self) -> &'static str {
        "ModifierOnLocalVariable"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::LOCAL_VAR_DECL {
            return;
        }
        // Check modifier keywords as direct tokens of LOCAL_VAR_DECL
        // (public, private, protected, static) and modifier keywords inside
        // MODIFIER_LIST (final, annotations).
        for child in node.children_with_tokens() {
            match child {
                rowan::NodeOrToken::Token(tok) => {
                    if is_java_modifier(tok.kind()) && tok.kind() != SyntaxKind::FINAL_KW {
                        out.push(Diagnostic::new(
                            DiagnosticKind::JModifierOnLocalVariable,
                            tok.text_range(),
                        ));
                    }
                }
                rowan::NodeOrToken::Node(n) => {
                    if n.kind() == SyntaxKind::MODIFIER_LIST {
                        for (kind, range) in modifier_tokens(&n) {
                            if kind != SyntaxKind::FINAL_KW {
                                out.push(Diagnostic::new(
                                    DiagnosticKind::JModifierOnLocalVariable,
                                    range,
                                ));
                            }
                        }
                    }
                }
            }
        }
    }
}

pub(super) struct CatchParameterWithIllegalModifier;

impl SyntaxCheck for CatchParameterWithIllegalModifier {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::JCatchParameterWithIllegalModifier]
    }

    fn name(&self) -> &'static str {
        "CatchParameterWithIllegalModifier"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::CATCH_CLAUSE {
            return;
        }
        // javac reports the modifier at the parameter's name.
        let flags_position = javac_flags_position(node);
        for child in node.children() {
            if child.kind() == SyntaxKind::MODIFIER_LIST {
                for (kind, range) in modifier_tokens(&child) {
                    if kind != SyntaxKind::FINAL_KW {
                        let d = Diagnostic::new(
                            DiagnosticKind::JCatchParameterWithIllegalModifier,
                            range,
                        );
                        out.push(match flags_position {
                            Some(offset) => d.with_reported_at(offset),
                            None => d,
                        });
                    }
                }
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// ADR-0391 outcome 1: every declaration kind that carries modifiers has
    /// a row in every context it can appear in.
    #[test]
    fn modifier_table_has_a_row_for_every_declaration_kind() {
        use DeclContext::*;
        let contexts = [
            TopLevel,
            ClassMember,
            EnumMember,
            InterfaceMember,
            AnnotationMember,
            Local,
        ];
        for kind in [
            SyntaxKind::CLASS_DECL,
            SyntaxKind::INTERFACE_DECL,
            SyntaxKind::ENUM_DECL,
            SyntaxKind::RECORD_DECL,
            SyntaxKind::ANNOTATION_DECL,
            SyntaxKind::PARAM,
            SyntaxKind::RECORD_COMPONENT,
        ] {
            for context in contexts {
                assert!(
                    allowed_modifiers(kind, context).is_some(),
                    "{kind:?} in {context:?}"
                );
            }
        }
        for kind in [
            SyntaxKind::METHOD_DECL,
            SyntaxKind::CONSTRUCTOR_DECL,
            SyntaxKind::FIELD_DECL,
        ] {
            for context in [ClassMember, EnumMember, InterfaceMember, AnnotationMember] {
                assert!(
                    allowed_modifiers(kind, context).is_some(),
                    "{kind:?} in {context:?}"
                );
            }
        }
    }
}
