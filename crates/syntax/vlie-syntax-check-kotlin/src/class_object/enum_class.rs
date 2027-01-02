// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Structural checks for `enum class` declarations, constructors, and entries.

use smol_str::SmolStr;
use vlie_ast_kotlin::{HasPrimaryConstructor, KtClassDecl};
use vlie_core::{FileId, Language};
use vlie_diagnostics::{Diagnostic, DiagnosticKind};
use vlie_syntax::analysis::{ParentMap, SyntaxCheck};
use vlie_syntax::parser::{AstNode, SyntaxNode};
use vlie_syntax_kind::SyntaxKind;

use super::{decl_name, is_enum_class, modifier_token_range, param_is_vararg};

/// K14008 — an `enum class` that declares type parameters, which enums never
/// permit. Dispatched on `KT_CLASS_DECL`.
pub(in super::super) struct TypeParametersInEnum;

impl SyntaxCheck for TypeParametersInEnum {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KTypeParametersInEnum]
    }

    fn name(&self) -> &'static str {
        "KTypeParametersInEnum"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        if let Some(type_params) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        {
            out.push(Diagnostic::new(
                DiagnosticKind::KTypeParametersInEnum,
                type_params.text_range(),
            ));
        }
    }
}

/// K14011 — an enum constructor (primary or secondary) carrying an explicit
/// visibility modifier, which is forbidden because enum constructors are
/// implicitly private. Dispatched on `KT_CLASS_DECL`; one diagnostic per
/// offending constructor.
pub(in super::super) struct NonPrivateConstructorInEnum;

impl SyntaxCheck for NonPrivateConstructorInEnum {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KNonPrivateConstructorInEnum]
    }

    fn name(&self) -> &'static str {
        "KNonPrivateConstructorInEnum"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        for c in node.children().filter(|c| {
            c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR || c.kind() == SyntaxKind::KT_CLASS_BODY
        }) {
            if c.kind() == SyntaxKind::KT_PRIMARY_CONSTRUCTOR {
                if let Some(range) = modifier_token_range(&c, |text| {
                    matches!(text, "public" | "protected" | "internal")
                }) {
                    out.push(Diagnostic::new(
                        DiagnosticKind::KNonPrivateConstructorInEnum,
                        range,
                    ));
                }
            } else {
                for secondary in c
                    .children()
                    .filter(|m| m.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
                {
                    if let Some(range) = modifier_token_range(&secondary, |text| {
                        matches!(text, "public" | "protected" | "internal")
                    }) {
                        out.push(Diagnostic::new(
                            DiagnosticKind::KNonPrivateConstructorInEnum,
                            range,
                        ));
                    }
                }
            }
        }
    }
}

/// K24003 — an enum secondary constructor delegates to a superclass constructor
/// with `super(...)`. Enum classes implicitly extend `kotlin.Enum` with a
/// synthetic superclass constructor that can never be delegated to explicitly.
/// Purely structural; dispatched on `KT_CLASS_DECL`.
pub(in super::super) struct DelegationSuperCallInEnumConstructor;

impl SyntaxCheck for DelegationSuperCallInEnumConstructor {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDelegationSuperCallInEnumConstructor]
    }

    fn name(&self) -> &'static str {
        "KDelegationSuperCallInEnumConstructor"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        for sec in node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
            .flat_map(|body| body.children())
            .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        {
            if let Some(call) = sec
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)
                && call
                    .children_with_tokens()
                    .any(|c| c.kind() == SyntaxKind::KT_SUPER_KW)
            {
                out.push(Diagnostic::new(
                    DiagnosticKind::KDelegationSuperCallInEnumConstructor,
                    call.text_range(),
                ));
            }
        }
    }
}

/// Returns `(min_required, max_total)` parameter arity for a constructor's
/// parameter list, or `None` if any parameter is `vararg` (unbounded arity).
fn constructor_arity_range(
    ctor: &SyntaxNode,
    param_list_kind: SyntaxKind,
    param_kind: SyntaxKind,
) -> Option<(usize, usize)> {
    let params: Vec<SyntaxNode> = ctor
        .children()
        .filter(|c| c.kind() == param_list_kind)
        .flat_map(|pl| pl.children())
        .filter(|c| c.kind() == param_kind)
        .collect();
    if params.iter().any(param_is_vararg) {
        return None;
    }
    let min = params
        .iter()
        .filter(|p| !p.children_with_tokens().any(|e| e.kind() == SyntaxKind::EQ))
        .count();
    Some((min, params.len()))
}

/// K14027 — an enum entry's constructor-call argument count is incompatible
/// with every constructor declared on the enum class (primary, secondary, or
/// the implicit zero-argument primary constructor when no constructors are
/// declared). Pure CST arity check, no resolution: bails if any constructor has
/// a `vararg` parameter; per entry, a spread (`*args`) or a lambda argument
/// bails that entry only. Dispatched on `KT_CLASS_DECL`.
pub(in super::super) struct EnumEntryConstructorArityMismatch;

impl SyntaxCheck for EnumEntryConstructorArityMismatch {
    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KEnumEntryConstructorArityMismatch]
    }

    fn name(&self) -> &'static str {
        "KEnumEntryConstructorArityMismatch"
    }

    fn languages(&self) -> &'static [Language] {
        super::super::LANGUAGES
    }

    fn visit(
        &self,
        node: &SyntaxNode,
        _parent_map: &ParentMap,
        _file: FileId,
        _language: Language,
        out: &mut Vec<Diagnostic>,
    ) {
        if node.kind() != SyntaxKind::KT_CLASS_DECL || !is_enum_class(node) {
            return;
        }
        let Some((class_name, _)) = decl_name(node) else {
            return;
        };
        let Some(body) = node
            .children()
            .find(|c| c.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };

        let mut ranges = Vec::new();
        if let Some(primary) =
            KtClassDecl::cast(node.clone()).and_then(|class_decl| class_decl.primary_constructor())
        {
            let Some(range) = constructor_arity_range(
                primary.syntax(),
                SyntaxKind::KT_CLASS_PARAM_LIST,
                SyntaxKind::KT_CLASS_PARAM,
            ) else {
                return;
            };
            ranges.push(range);
        }
        for secondary in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_SECONDARY_CONSTRUCTOR)
        {
            let Some(range) = constructor_arity_range(
                &secondary,
                SyntaxKind::KT_PARAM_LIST,
                SyntaxKind::KT_PARAM,
            ) else {
                return;
            };
            ranges.push(range);
        }
        if ranges.is_empty() {
            ranges.push((0, 0));
        }

        ranges.sort_unstable();
        ranges.dedup();
        let mut max_end = 0;
        let prefix_maxima: Vec<usize> = ranges
            .iter()
            .map(|&(_, hi)| {
                max_end = max_end.max(hi);
                max_end
            })
            .collect();
        let matches_any = |count: usize| {
            let end = ranges.partition_point(|&(lo, _)| lo <= count);
            end.checked_sub(1)
                .is_some_and(|index| count <= prefix_maxima[index])
        };
        let expected_arity = SmolStr::new(
            ranges
                .iter()
                .map(|&(lo, hi)| {
                    if lo == hi {
                        lo.to_string()
                    } else {
                        format!("{lo}..{hi}")
                    }
                })
                .collect::<Vec<_>>()
                .join(" or "),
        );

        for entry in body
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_ENUM_ENTRY)
        {
            let Some((entry_name, entry_range)) = decl_name(&entry) else {
                continue;
            };
            let Some(arg_list) = entry
                .children()
                .find(|c| c.kind() == SyntaxKind::KT_VALUE_ARG_LIST)
            else {
                if !matches_any(0) {
                    out.push(Diagnostic::with_args(
                        DiagnosticKind::KEnumEntryConstructorArityMismatch,
                        entry_range,
                        [
                            entry_name,
                            SmolStr::new_static("0"),
                            class_name.clone(),
                            expected_arity.clone(),
                        ],
                    ));
                }
                continue;
            };
            let args: Vec<SyntaxNode> = arg_list
                .children()
                .filter(|c| c.kind() == SyntaxKind::KT_VALUE_ARG)
                .collect();
            let bail = args.iter().any(|a| {
                a.children().any(|c| {
                    matches!(
                        c.kind(),
                        SyntaxKind::KT_SPREAD_EXPR | SyntaxKind::KT_LAMBDA_EXPR
                    )
                })
            });
            if bail {
                continue;
            }
            let count = args.len();
            if !matches_any(count) {
                out.push(Diagnostic::with_args(
                    DiagnosticKind::KEnumEntryConstructorArityMismatch,
                    entry_range,
                    [
                        entry_name,
                        SmolStr::new(count.to_string()),
                        class_name.clone(),
                        expected_arity.clone(),
                    ],
                ));
            }
        }
    }
}
