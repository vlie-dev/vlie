// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Constructs javac's parser rejects by their shape, each reported where
//! javac reports it (RES-1036 table LP).
//!
//! J01078 — ArrayCreationDimensionAndInitializer
//! J01079 — ArrayDimensionMissing
//! J01080 — ArrayCreationWithDiamond
//! J01081 — DefaultLabelNotAllowed
//! J01082 — GuardNotAllowed
//! J01084 — VarargsAndOldArraySyntax
//! J01085 — RecordComponentOldArraySyntax
//! J01086 — ReceiverArrayOrVarargs
//! J01087 — RestrictedTypeNotAllowed
//! J01088 — AnnotationOnClassLiteral
//! J01089 — DotClassExpected
//! J01090 — CreationArgumentsExpected
//! J01091 — DimensionAfterEmptyBrackets
//! J01092 — TypeArgumentsWithoutQualifier
//! J01093 — NonSealedSpelling
//! J01094 — UnnamedVariableWithoutInitializer
//! J02010 — ModifierNotAllowed, on a pattern
//! J01101 — AnnotationValueMustBeNameValue
//! J01103 — InvalidMethodDeclaration, a method with no result type
//! J01104 — InvalidYield, an unqualified call of a method named `yield`
//! J14019 — InitializerInInterface
//! J14020 — RecordComponentModifier

use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind, JavacStage};
use vlie_syntax_kind::SyntaxKind;

use super::restricted::single_ident;
use vlie_ast_java::CallExpr;
use vlie_syntax::analysis::{
    ParentMap, SyntaxCheck, SyntaxContext, checked_after_construct, reported_after_construct,
};
use vlie_syntax::parser::{AstNode, SyntaxNode, SyntaxToken};

pub(super) struct StructureCheck;

impl SyntaxCheck for StructureCheck {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::JArrayCreationDimensionAndInitializer,
            DiagnosticKind::JArrayDimensionMissing,
            DiagnosticKind::JArrayCreationWithDiamond,
            DiagnosticKind::JDefaultLabelNotAllowed,
            DiagnosticKind::JGuardNotAllowed,
            DiagnosticKind::JVarargsAndOldArraySyntax,
            DiagnosticKind::JRecordComponentOldArraySyntax,
            DiagnosticKind::JReceiverArrayOrVarargs,
            DiagnosticKind::JRestrictedTypeNotAllowed,
            DiagnosticKind::JAnnotationOnClassLiteral,
            DiagnosticKind::JDotClassExpected,
            DiagnosticKind::JCreationArgumentsExpected,
            DiagnosticKind::JDimensionAfterEmptyBrackets,
            DiagnosticKind::JTypeArgumentsWithoutQualifier,
            DiagnosticKind::JNonSealedSpelling,
            DiagnosticKind::JCompactSourceFileWithPackage,
            DiagnosticKind::JUnnamedVariableWithoutInitializer,
            DiagnosticKind::JModifierNotAllowed,
            DiagnosticKind::JInitializerInInterface,
            DiagnosticKind::JRecordComponentModifier,
            DiagnosticKind::JAnnotationValueMustBeNameValue,
            DiagnosticKind::JInvalidMethodDeclaration,
            DiagnosticKind::JInvalidYield,
            DiagnosticKind::ReferenceTypeRequired,
            DiagnosticKind::UnexpectedType,
        ]
    }

    fn name(&self) -> &'static str {
        "JStructureCheck"
    }

    fn languages(&self) -> &'static [Language] {
        &[Language::Java]
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        parent_map: &ParentMap,
        file: FileId,
        language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        self.visit_with_context(
            node,
            parent_map,
            &SyntaxContext::new(Default::default()),
            file,
            language,
            out,
        );
    }

    fn visit_with_context(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        context: &SyntaxContext,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        use SyntaxKind::*;
        let release = context.java_version();
        match node.kind() {
            NEW_ARRAY_EXPR => array_creation(node, out),
            NEW_EXPR => {
                // `new T` needs `(...)`; an array creation is its own node.
                let has_args = node.children().any(|c| c.kind() == ARG_LIST);
                let has_body = node.children().any(|c| c.kind() == CLASS_BODY);
                if !has_args && !has_body {
                    // javac reports the `(` or `[` it expected at the end
                    // of the type.
                    let range = node.text_range();
                    out.push(
                        Diagnostic::new(DiagnosticKind::JCreationArgumentsExpected, range)
                            .with_reported_at(range.end()),
                    );
                }
                diamond_in_array_type(node, out);
            }
            SWITCH_RULE | SWITCH_CASE => case_labels(node, context, out),
            PARAM => parameter(node, release, out),
            RECORD_COMPONENT => record_component(node, out),
            LOCAL_VAR_DECL
                if vlie_core::JavaFeature::UnnamedVariables.status(release)
                    == vlie_core::FeatureStatus::Final =>
            {
                unnamed_without_initializer(node, out);
            }
            FIELD_DECL => restricted_var_type(node, release, out),
            CLASS_DECL | INTERFACE_DECL | ENUM_DECL | RECORD_DECL => {
                restricted_declaration_name(node, release, out);
            }
            CLASS_TYPE => restricted_type_use(node, release, out),
            TYPE_PATTERN => type_pattern(node, release, out),
            CLASS_LITERAL_EXPR => {
                if let Some(annotation) = node.descendants().find(|d| d.kind() == ANNOTATION) {
                    // javac reports it once it has read the `.class`.
                    out.push(reported_after_construct(
                        Diagnostic::new(
                            DiagnosticKind::JAnnotationOnClassLiteral,
                            annotation.text_range(),
                        ),
                        &node.clone().into(),
                    ));
                }
            }
            METHOD_REF_EXPR => {
                // A constructor reference needs a class or array type.
                if let Some(operand) = node
                    .children()
                    .next()
                    .filter(|n| n.kind() == PRIMITIVE_TYPE)
                    && let Some(primitive) = primitive_keyword_token(&operand)
                    && node.children_with_tokens().any(|e| e.kind() == NEW_KW)
                {
                    out.push(
                        Diagnostic::with_args(
                            DiagnosticKind::ReferenceTypeRequired,
                            primitive.text_range(),
                            [smol_str::SmolStr::new(primitive.text())],
                        )
                        .with_javac_stage(JavacStage::Attribution),
                    );
                }
            }
            NAME_EXPR => {
                // A primitive type standing as an expression, `Object c = int;`.
                if node
                    .parent()
                    .is_some_and(|p| !matches!(p.kind(), CLASS_LITERAL_EXPR | METHOD_REF_EXPR))
                    && let Some(primitive) = primitive_keyword_token(node)
                {
                    // The type is the primitive and the `[]` pairs after it,
                    // as in `int[]`, and javac reports the `.class` it
                    // expected at the token after the whole type (ADR-0531).
                    let significant = |t: &SyntaxToken| {
                        std::iter::successors(t.next_token(), |n| n.next_token())
                            .find(|n| !n.kind().is_trivia())
                    };
                    let mut last = primitive.clone();
                    let mut written = String::from(primitive.text());
                    while let Some(open) = significant(&last).filter(|t| t.kind() == L_BRACKET)
                        && let Some(close) = significant(&open).filter(|t| t.kind() == R_BRACKET)
                    {
                        last = close;
                        written.push_str("[]");
                    }
                    let range = rowan::TextRange::new(
                        primitive.text_range().start(),
                        last.text_range().end(),
                    );
                    // javac attributes the type it wrapped in an erroneous tree
                    // and reports it where a value is expected, at the first
                    // `[` of an array type and else at the primitive.
                    let type_at = significant(&primitive)
                        .filter(|t| t.kind() == L_BRACKET)
                        .unwrap_or_else(|| primitive.clone());
                    out.push(reported_after_construct(
                        Diagnostic::new(DiagnosticKind::JDotClassExpected, range),
                        &last.into(),
                    ));
                    out.push(
                        Diagnostic::with_args(
                            DiagnosticKind::UnexpectedType,
                            range,
                            [smol_str::SmolStr::new(written)],
                        )
                        .with_reported_at(type_at.text_range().start())
                        .with_javac_stage(JavacStage::Attribution),
                    );
                }
                // A reference array type standing as an expression,
                // `String[] + 3`: javac's parser reads the type and reports
                // the `.class` it expected after it, and attribution the
                // type where a value is required, at its first `[`.
                if let Some(array) = node.children().next().filter(|c| c.kind() == ARRAY_TYPE)
                    && node
                        .parent()
                        .is_some_and(|p| !matches!(p.kind(), CLASS_LITERAL_EXPR | METHOD_REF_EXPR))
                {
                    let range = array.text_range();
                    let written = vlie_syntax::positioning::type_text(&array);
                    out.push(reported_after_construct(
                        Diagnostic::new(DiagnosticKind::JDotClassExpected, range),
                        &array.clone().into(),
                    ));
                    out.push(
                        Diagnostic::with_args(
                            DiagnosticKind::UnexpectedType,
                            range,
                            [smol_str::SmolStr::new(written)],
                        )
                        .with_reported_at(vlie_syntax::positioning::javac_expression_position(
                            &array,
                        ))
                        .with_javac_stage(JavacStage::Attribution),
                    );
                }
            }
            ANNOTATION => annotation_elements(node, out),
            CONSTRUCTOR_DECL => constructor_name(node, out),
            CALL_EXPR => {
                if release >= vlie_core::JavaVersion(14)
                    && let Some(callee) = unqualified_yield_callee(node)
                {
                    out.push(Diagnostic::new(DiagnosticKind::JInvalidYield, callee));
                }
                // `<T>m()`: type arguments with no qualifier before them. A
                // generic constructor's invocation, `<T>this(...)` or
                // `<T>super(...)`, takes them there (JLS 8.8.7.1).
                if node
                    .children_with_tokens()
                    .find(|e| !e.kind().is_trivia())
                    .is_some_and(|e| e.kind() == TYPE_ARG_LIST)
                    && CallExpr::cast(node.clone())
                        .is_none_or(|call| call.constructor_invocation_keyword().is_none())
                    && let Some(args) = node.children().find(|c| c.kind() == TYPE_ARG_LIST)
                {
                    // javac reads the `<` as an operator and reports the
                    // expression it can't start at the name after the `>`.
                    out.push(reported_after_construct(
                        Diagnostic::new(
                            DiagnosticKind::JTypeArgumentsWithoutQualifier,
                            args.text_range(),
                        ),
                        &args.into(),
                    ));
                }
            }
            MODIFIER_LIST => non_sealed_spelling(node, out),
            SOURCE_FILE => {
                // JLS 7.3: a compact source file's class is in the unnamed package.
                let implicit_class = node.children().any(|c| {
                    c.kind() == CLASS_DECL
                        && !c.children_with_tokens().any(|t| t.kind() == CLASS_KW)
                });
                if implicit_class
                    && let Some(package) = node.children().find(|c| c.kind() == PACKAGE_DECL)
                {
                    out.push(Diagnostic::new(
                        DiagnosticKind::JCompactSourceFileWithPackage,
                        package.text_range(),
                    ));
                }
            }
            INITIALIZER_BLOCK
                if node
                    .parent()
                    .and_then(|body| body.parent())
                    .is_some_and(|decl| {
                        matches!(decl.kind(), INTERFACE_DECL | ANNOTATION_DECL)
                    }) =>
            {
                let at = node
                    .children()
                    .find(|c| c.kind() == BLOCK)
                    .map_or_else(|| node.text_range(), |b| b.text_range());
                out.push(Diagnostic::new(DiagnosticKind::JInitializerInInterface, at));
            }
            _ => {}
        }
    }
}

/// The `yield` of a call `yield(...)` with no qualifier, which from Java 14
/// on reads as no method call: a method named `yield` is called qualified,
/// as `this.yield(...)` (JLS 3.9).
pub(super) fn unqualified_yield_callee(call: &SyntaxNode) -> Option<rowan::TextRange> {
    let callee = call.children().next()?;
    if callee.kind() != SyntaxKind::NAME_EXPR {
        return None;
    }
    let mut tokens = callee
        .descendants_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia());
    let name = tokens.next()?;
    (name.text() == "yield" && tokens.next().is_none()).then(|| name.text_range())
}

/// JLS 9.7.1: in an annotation with more than one element, each is a
/// `name = value` pair. javac checks it while it attributes the annotation,
/// and reports each element that isn't one.
fn annotation_elements(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let elements: Vec<SyntaxNode> = node
        .children()
        .filter(|c| c.kind() == ANNOTATION_ELEM)
        .collect();
    // javac reads another element after each comma, a missing one included.
    let after_a_comma = node
        .children_with_tokens()
        .any(|child| child.kind() == COMMA);
    if elements.len() < 2 && !after_a_comma {
        return;
    }
    for element in &elements {
        // A missing value (for example after a trailing comma) is an empty
        // recovery node. Its syntax diagnostic already points at the token.
        if !element.text_range().is_empty() && !element.children().any(|c| c.kind() == NAME_REF) {
            // javac reports it at the value's own position, the operator of
            // `name == "fred"`, so an error inside the value, such as the
            // unresolved `name`, keeps its position (ADR-0531).
            let diagnostic = Diagnostic::new(
                DiagnosticKind::JAnnotationValueMustBeNameValue,
                element.text_range(),
            );
            out.push(match element.children().next() {
                Some(value) => diagnostic
                    .with_reported_at(vlie_syntax::positioning::javac_expression_position(&value)),
                None => diagnostic,
            });
        }
    }
}

/// A constructor whose name isn't its class's: javac reads `m() {}` in a
/// class `C` as a method with its result type missing, and so does it in an
/// anonymous class and a compact source file's class, which have no
/// constructor of that name. In an interface javac finds the method's name
/// missing instead, a parse error this check leaves alone.
fn constructor_name(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let Some(name) = node.children().find(|c| c.kind() == NAME) else {
        return;
    };
    let owner = node.parent().and_then(|body| body.parent());
    if owner
        .as_ref()
        .is_some_and(|o| matches!(o.kind(), INTERFACE_DECL | ANNOTATION_DECL))
    {
        return;
    }
    let class_name = owner.as_ref().and_then(|owner| match owner.kind() {
        CLASS_DECL | ENUM_DECL | RECORD_DECL => owner
            .children()
            .find(|c| c.kind() == NAME)
            .and_then(|n| name_token(&n)),
        _ => None,
    });
    let Some(name_token) = name_token(&name) else {
        return;
    };
    if class_name.as_ref().map(|t| t.text()) != Some(name_token.text()) {
        out.push(Diagnostic::new(
            DiagnosticKind::JInvalidMethodDeclaration,
            name_token.text_range(),
        ));
    }
}

/// The identifier a `NAME` node holds, its trivia aside.
fn name_token(name: &SyntaxNode) -> Option<SyntaxToken> {
    name.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == SyntaxKind::IDENT)
}

fn is_primitive_keyword(kind: SyntaxKind) -> bool {
    use SyntaxKind::*;
    matches!(
        kind,
        BOOLEAN_KW | BYTE_KW | SHORT_KW | INT_KW | LONG_KW | CHAR_KW | FLOAT_KW | DOUBLE_KW
    )
}

/// `new T[...]...{...}`: each bracket pair either holds a dimension or is
/// empty, and empty ones come last (JLS 15.10.1).
fn array_creation(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    // Each bracket pair's dimension expression, `None` for an empty pair.
    let mut dimensions: Vec<Option<rowan::TextRange>> = Vec::new();
    let mut in_bracket = false;
    let mut expr = None;
    for element in node.children_with_tokens() {
        match element.kind() {
            L_BRACKET => {
                in_bracket = true;
                expr = None;
            }
            R_BRACKET if in_bracket => {
                dimensions.push(expr);
                in_bracket = false;
            }
            k if in_bracket && !k.is_trivia() => {
                expr.get_or_insert(element.text_range());
            }
            _ => {}
        }
    }
    if !node.children_with_tokens().any(|e| e.kind() == L_BRACKET) {
        // `new int`: javac reports the `[` it expected at the end of the type.
        let range = node.text_range();
        out.push(
            Diagnostic::new(DiagnosticKind::JCreationArgumentsExpected, range)
                .with_reported_at(range.end()),
        );
        return;
    }
    let initializer = node.children().find(|c| c.kind() == ARRAY_INIT_EXPR);
    let any_dimension = dimensions.iter().any(Option::is_some);
    if any_dimension && let Some(init) = &initializer {
        // javac reports it once it has read the initializer.
        out.push(checked_after_construct(
            Diagnostic::new(
                DiagnosticKind::JArrayCreationDimensionAndInitializer,
                init.text_range(),
            ),
            &node.clone().into(),
        ));
    } else if !any_dimension && initializer.is_none() && !dimensions.is_empty() {
        // javac reports it once it has read the brackets.
        out.push(reported_after_construct(
            Diagnostic::new(DiagnosticKind::JArrayDimensionMissing, node.text_range()),
            &node.clone().into(),
        ));
    }
    // javac expects the `]` of an empty pair where the size stands.
    if let Some(first_empty) = dimensions.iter().position(Option::is_none)
        && let Some(size) = dimensions[first_empty..].iter().find_map(|d| *d)
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JDimensionAfterEmptyBrackets,
            size,
        ));
    }
    diamond_in_array_type(node, out);
}

/// A diamond on the element type of an array creation, `new List<>[3]`.
fn diamond_in_array_type(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    if node.kind() != SyntaxKind::NEW_ARRAY_EXPR {
        return;
    }
    let diamond = node
        .children()
        .find(|c| c.kind() == SyntaxKind::CLASS_TYPE)
        .and_then(|t| t.children().find(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST))
        .filter(|args| !args.children().any(|a| a.kind() == SyntaxKind::TYPE_ARG));
    if let Some(diamond) = diamond {
        // javac reports it once it has read the dimensions.
        out.push(checked_after_construct(
            Diagnostic::new(
                DiagnosticKind::JArrayCreationWithDiamond,
                diamond.text_range(),
            ),
            &node.clone().into(),
        ));
    }
}

/// `default` among other labels, and a guard after a label holding no
/// pattern (JLS 14.11.1).
fn case_labels(node: &SyntaxNode, context: &SyntaxContext, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let elements: Vec<_> = node
        .children_with_tokens()
        .take_while(|e| !matches!(e.kind(), ARROW | COLON))
        .filter(|e| !e.kind().is_trivia())
        .collect();
    let starts_with_case = elements.first().is_some_and(|e| e.kind() == CASE_KW);
    if starts_with_case && let Some(default) = elements.iter().find(|e| e.kind() == DEFAULT_KW) {
        // `case null, default` is the one list `default` may close; a bare
        // `case default` is no such list.
        let is_null = |e: &rowan::NodeOrToken<SyntaxNode, SyntaxToken>| {
            e.kind() == LITERAL_EXPR
                && e.as_node()
                    .is_some_and(|n| n.children_with_tokens().any(|t| t.kind() == NULL_LITERAL))
        };
        let null_default = elements.iter().any(is_null)
            && elements
                .iter()
                .all(|e| matches!(e.kind(), CASE_KW | COMMA | DEFAULT_KW) || is_null(e));
        if !null_default
            && super::version_gates::feature_available(
                vlie_core::JavaFeature::PatternMatchingSwitch,
                context,
            )
        {
            out.push(Diagnostic::new(
                DiagnosticKind::JDefaultLabelNotAllowed,
                default.text_range(),
            ));
        }
    }
    let guard = elements.iter().position(|e| {
        e.as_token()
            .is_some_and(|t| t.kind() == IDENT && t.text() == "when")
    });
    if let Some(at) = guard {
        let pattern_label = elements[..at]
            .iter()
            .any(|e| matches!(e.kind(), TYPE_PATTERN | RECORD_PATTERN | UNNAMED_PATTERN));
        if !pattern_label {
            // javac reports it once it has read the guard's expression,
            // the last element before the `->` or `:`.
            out.push(checked_after_construct(
                Diagnostic::new(DiagnosticKind::JGuardNotAllowed, elements[at].text_range()),
                &elements[elements.len() - 1],
            ));
        }
    }
}

fn parameter(node: &SyntaxNode, release: vlie_core::JavaVersion, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let varargs = token_of(node, ELLIPSIS);
    let receiver = token_of(node, THIS_KW);
    let brackets_after_name = node
        .children()
        .skip_while(|c| c.kind() != NAME)
        .find(|c| c.kind() == DIMENSIONS);
    let receiver_brackets = node.children().find(|c| c.kind() == DIMENSIONS);
    if let Some(receiver) = &receiver {
        if varargs.is_some() || receiver_brackets.is_some() {
            // javac reports it once it has read the receiver.
            out.push(reported_after_construct(
                Diagnostic::new(
                    DiagnosticKind::JReceiverArrayOrVarargs,
                    receiver.text_range(),
                ),
                &receiver.clone().into(),
            ));
        }
    } else if varargs.is_some()
        && let Some(brackets) = &brackets_after_name
    {
        // The brackets after the name are what javac points at.
        out.push(Diagnostic::new(
            DiagnosticKind::JVarargsAndOldArraySyntax,
            brackets.text_range(),
        ));
    }
    // `var` types a lambda parameter only (JLS 15.27.1).
    let in_lambda = node.ancestors().skip(1).find_map(|a| match a.kind() {
        LAMBDA_EXPR => Some(true),
        METHOD_DECL | CONSTRUCTOR_DECL | CATCH_CLAUSE | RECORD_DECL => Some(false),
        _ => None,
    });
    if in_lambda == Some(false)
        && release.restricts_type_name("var")
        && let Some(var) = node.children().find(|c| c.kind() == VAR_TYPE)
        && !var.children().any(|c| c.kind() == TYPE_ARG_LIST)
    {
        push_restricted(var.text_range(), "var", out);
    }
}

fn record_component(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    let tokens: Vec<_> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .filter(|t| !t.kind().is_trivia())
        .collect();
    // The parser reads contextual modifiers here as direct tokens, just
    // like the reserved modifier keywords. A type and the component name
    // have nodes of their own. Keep the range of the first invalid word,
    // including the three tokens that spell `non-sealed`.
    if let Some(range) = tokens.iter().enumerate().find_map(|(i, token)| {
        if is_modifier_keyword(token.kind()) || token.kind() == IDENT && token.text() == "sealed" {
            Some(token.text_range())
        } else if token.kind() == IDENT
            && token.text() == "non"
            && let Some(suffix) = tokens.get(i + 1..i + 3)
            && suffix[0].kind() == MINUS
            && suffix[1].kind() == IDENT
            && suffix[1].text() == "sealed"
        {
            Some(token.text_range().cover(suffix[1].text_range()))
        } else {
            None
        }
    }) {
        out.push(Diagnostic::new(
            DiagnosticKind::JRecordComponentModifier,
            range,
        ));
    }
    // The brackets after the name are what javac points at.
    if let Some(brackets) = node
        .children()
        .skip_while(|c| c.kind() != NAME)
        .find(|c| c.kind() == DIMENSIONS)
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JRecordComponentOldArraySyntax,
            brackets.text_range(),
        ));
    }
}

fn is_modifier_keyword(kind: SyntaxKind) -> bool {
    use SyntaxKind::*;
    matches!(
        kind,
        FINAL_KW
            | STATIC_KW
            | PUBLIC_KW
            | PROTECTED_KW
            | PRIVATE_KW
            | ABSTRACT_KW
            | TRANSIENT_KW
            | VOLATILE_KW
            | SYNCHRONIZED_KW
            | NATIVE_KW
            | STRICTFP_KW
            | DEFAULT_KW
    )
}

/// `int _;` as a statement: an unnamed local needs its initializer.
fn unnamed_without_initializer(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    if !node
        .parent()
        .is_some_and(|p| matches!(p.kind(), BLOCK | SWITCH_CASE | SWITCH_RULE))
    {
        return;
    }
    for declarator in node.children().filter(|c| c.kind() == DECLARATOR) {
        let unnamed = declarator
            .children()
            .find(|c| c.kind() == NAME)
            .is_some_and(|n| vlie_syntax::positioning::source_text(&n) == "_");
        if unnamed && token_of(&declarator, EQ).is_none() {
            // javac reports the `=` it expected at the end of the `_`.
            let range = declarator.text_range();
            out.push(
                Diagnostic::new(DiagnosticKind::JUnnamedVariableWithoutInitializer, range)
                    .with_reported_at(range.end()),
            );
        }
    }
}

/// `var` on a field (JLS 14.4: `var` types only a local variable). A `var`
/// given type arguments is a reference to a type that can't exist, which
/// javac reports as it attributes the declaration.
fn restricted_var_type(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    if release.restricts_type_name("var")
        && let Some(var) = node.children().find(|c| c.kind() == SyntaxKind::VAR_TYPE)
        && !var
            .children()
            .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST)
    {
        push_restricted(var.text_range(), "var", out);
    }
}

fn restricted_declaration_name(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    let name = node.children().find(|c| c.kind() == SyntaxKind::NAME);
    if let Some((text, range)) = name.and_then(|name| single_ident(&name))
        && release.restricts_type_name(&text)
    {
        push_restricted(range, &text, out);
    }
}

/// A simple type named by a restricted identifier, `yield g()`.
fn restricted_type_use(
    node: &SyntaxNode,
    release: vlie_core::JavaVersion,
    out: &mut Vec<Diagnostic>,
) {
    let refs: Vec<SyntaxNode> = node
        .children()
        .filter(|c| c.kind() == SyntaxKind::NAME_REF)
        .collect();
    if let [only] = refs.as_slice()
        && let Some((text, range)) = single_ident(only)
        && release.restricts_type_name(&text)
    {
        let diagnostic = Diagnostic::with_args(
            DiagnosticKind::JRestrictedTypeNotAllowed,
            range,
            [text.clone()],
        );
        // javac reads `record x` at the start of a variable declaration
        // as a record header. The missing `(` is found after the declared
        // name. The CST still keeps the intended variable declaration,
        // so the edit points to the restricted type and records javac's
        // position separately.
        let position = (text == "record"
            && !node
                .children()
                .any(|c| c.kind() == SyntaxKind::TYPE_ARG_LIST))
        .then(|| record_header_end(node))
        .flatten();
        out.push(match position {
            Some(position) => diagnostic.with_reported_at(position),
            None => diagnostic,
        });
    }
}

fn record_header_end(ty: &SyntaxNode) -> Option<rowan::TextSize> {
    let decl = ty.parent()?;
    if !matches!(
        decl.kind(),
        SyntaxKind::FIELD_DECL | SyntaxKind::LOCAL_VAR_DECL
    ) {
        return None;
    }
    let declarator = decl
        .children()
        .find(|child| child.kind() == SyntaxKind::DECLARATOR)?;
    let name = declarator
        .children()
        .find(|child| child.kind() == SyntaxKind::NAME)?;
    single_ident(&name).map(|(_, range)| range.end())
}

fn type_pattern(node: &SyntaxNode, release: vlie_core::JavaVersion, out: &mut Vec<Diagnostic>) {
    use SyntaxKind::*;
    // `var` is a pattern's type only inside a record pattern.
    let top_level = node
        .parent()
        .is_some_and(|p| matches!(p.kind(), INSTANCEOF_EXPR | SWITCH_CASE | SWITCH_RULE));
    if top_level
        && release.restricts_type_name("var")
        && let Some(var) = node.children().find(|c| c.kind() == VAR_TYPE)
    {
        push_restricted(var.text_range(), "var", out);
    }
    // `instanceof final T` declares nothing for `final` to apply to. With no
    // type either, as in `R(final)`, the parser reports the missing type.
    let declares = node.children().any(|c| c.kind() == NAME);
    let typed = node
        .children()
        .any(|c| !matches!(c.kind(), MODIFIER_LIST | NAME));
    if !declares
        && typed
        && let Some(modifier) = node
            .children()
            .find(|c| c.kind() == MODIFIER_LIST)
            .and_then(|list| list.children_with_tokens().find(|e| e.kind() == FINAL_KW))
    {
        out.push(Diagnostic::new(
            DiagnosticKind::JModifierNotAllowed,
            modifier.text_range(),
        ));
    }
}

/// `non - sealed` is no keyword: `non-sealed` admits no white space.
fn non_sealed_spelling(node: &SyntaxNode, out: &mut Vec<Diagnostic>) {
    let tokens: Vec<SyntaxToken> = node
        .children_with_tokens()
        .filter_map(|e| e.into_token())
        .collect();
    for (i, token) in tokens.iter().enumerate() {
        if token.kind() != SyntaxKind::MINUS {
            continue;
        }
        let before = tokens[..i].iter().rev().find(|t| !t.kind().is_trivia());
        let after = tokens[i + 1..].iter().find(|t| !t.kind().is_trivia());
        if before.is_some_and(|t| t.text() == "non")
            && after.is_some_and(|t| t.text() == "sealed")
            && (tokens[i - 1].kind().is_trivia()
                || tokens.get(i + 1).is_some_and(|t| t.kind().is_trivia()))
        {
            let start = before.map_or(token.text_range(), |t| t.text_range());
            let end = after.map_or(token.text_range(), |t| t.text_range());
            out.push(Diagnostic::new(
                DiagnosticKind::JNonSealedSpelling,
                start.cover(end),
            ));
        }
    }
}

fn push_restricted(range: rowan::TextRange, name: &str, out: &mut Vec<Diagnostic>) {
    out.push(Diagnostic::with_args(
        DiagnosticKind::JRestrictedTypeNotAllowed,
        range,
        [smol_str::SmolStr::new(name)],
    ));
}

fn token_of(node: &SyntaxNode, kind: SyntaxKind) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| t.kind() == kind)
}

fn primitive_keyword_token(node: &SyntaxNode) -> Option<SyntaxToken> {
    node.children_with_tokens()
        .filter_map(|e| e.into_token())
        .find(|t| is_primitive_keyword(t.kind()))
        .or_else(|| {
            node.children()
                .filter(|c| c.kind() == SyntaxKind::ERROR)
                .flat_map(|err| err.children_with_tokens())
                .filter_map(|e| e.into_token())
                .find(|t| is_primitive_keyword(t.kind()))
        })
}
