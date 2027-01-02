// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Written and resolved callable signature equivalence for duplicate-member
//! and override checks (JLS 8.4.2, 8.4.4).

use std::fmt::Write as _;

use rustc_hash::FxHashMap;
use vlie_diagnostics::DiagnosticKind;
use vlie_parse_queries::SyntaxNode;
use vlie_syntax_kind::SyntaxKind;

use crate::semantic::SemanticContext;
use crate::semantic::common::ident_text;

/// Compare two written signatures by their declaration identities where the
/// parameter and bound types resolve. Text is the recovery key when those
/// types cannot be read. The semantic signatures are read lazily only for
/// overloads whose written keys differ.
pub struct DeclarationSignatures<'a, 'db> {
    cx: &'a SemanticContext<'db>,
    declaration: Option<SyntaxNode>,
    indexes: Option<Option<CallableIndexes<'db>>>,
    parameters: FxHashMap<u32, Option<vlie_inference_bodies::MemberParameters<'db>>>,
}

struct CallableIndexes<'db> {
    class: vlie_salsa::TypeId<'db>,
    written: FxHashMap<rowan::TextRange, u32>,
    implicit_enum: FxHashMap<String, u32>,
}

impl<'a, 'db> DeclarationSignatures<'a, 'db> {
    /// Build a lazy signature comparer over methods and constructors of
    /// `declaration`.
    pub fn new(cx: &'a SemanticContext<'db>, declaration: Option<SyntaxNode>) -> Self {
        Self {
            cx,
            declaration,
            indexes: None,
            parameters: FxHashMap::default(),
        }
    }

    fn indexes(&mut self) -> Option<&CallableIndexes<'db>> {
        let cx = self.cx;
        self.indexes
            .get_or_insert_with(|| {
                let declaration = self.declaration.as_ref()?;
                let class =
                    crate::semantic::common::java_declared_or_anonymous_class(cx, declaration)?;
                let callables =
                    crate::semantic::common::java_declared_callables(cx, class, declaration)?;
                let written = callables
                    .into_iter()
                    .map(|(index, _, syntax)| (syntax.text_range(), index))
                    .collect();
                let mut implicit_enum = FxHashMap::default();
                if declaration.kind() == SyntaxKind::ENUM_DECL {
                    let local = vlie_hir_queries::local_class_item(cx.db(), class);
                    if let Some(item) = local
                        .as_ref()
                        .or_else(|| crate::semantic::common::class_item_of(cx, class))
                    {
                        for (index, member) in item.members.iter().enumerate() {
                            if let vlie_item_tree::MemberItem::Method(method) = member
                                && method.ast_id == item.ast_id
                            {
                                implicit_enum.insert(method.name.to_string(), index as u32);
                            }
                        }
                    }
                }
                Some(CallableIndexes {
                    class,
                    written,
                    implicit_enum,
                })
            })
            .as_ref()
    }

    fn read_parameters(
        &mut self,
        class: vlie_salsa::TypeId<'db>,
        a: u32,
        b: u32,
    ) -> Option<(
        &vlie_inference_bodies::MemberParameters<'db>,
        &vlie_inference_bodies::MemberParameters<'db>,
    )> {
        let cx = self.cx;
        for index in [a, b] {
            self.parameters.entry(index).or_insert_with(|| {
                vlie_inference_bodies::member_parameters(
                    cx.db(),
                    &cx.import_map(),
                    class,
                    class,
                    index,
                )
            });
        }
        Some((
            self.parameters.get(&a)?.as_ref()?,
            self.parameters.get(&b)?.as_ref()?,
        ))
    }

    /// Whether the declarations have the same JLS 8.4.2 signature. A
    /// different spelling of one resolved type still denotes one signature.
    pub fn matches(
        &mut self,
        a: &SyntaxNode,
        a_written: &str,
        b: &SyntaxNode,
        b_written: &str,
    ) -> bool {
        if a_written == b_written {
            return true;
        }
        let Some(indexes) = self.indexes() else {
            return false;
        };
        let class = indexes.class;
        let (Some(&a), Some(&b)) = (
            indexes.written.get(&a.text_range()),
            indexes.written.get(&b.text_range()),
        ) else {
            return false;
        };
        let db = self.cx.db();
        self.read_parameters(class, a, b)
            .is_some_and(|(a, b)| a.same_signature(db, class, b) == Some(true))
    }

    /// The conflict with an implicit enum method, if any. javac enters
    /// these declarations before the written members and compares their
    /// value parameter types before comparing erasures.
    pub fn implicit_enum_conflict(
        &mut self,
        method: &SyntaxNode,
        name: &str,
    ) -> Option<DiagnosticKind> {
        if self.declaration.as_ref()?.kind() != SyntaxKind::ENUM_DECL {
            return None;
        }
        let indexes = self.indexes()?;
        let class = indexes.class;
        let a = *indexes.written.get(&method.text_range())?;
        let b = *indexes.implicit_enum.get(name)?;
        let cx = self.cx;
        let (written, implicit) = self.read_parameters(class, a, b)?;
        if written.same_parameter_types(cx.db(), class, implicit) == Some(true) {
            return Some(DiagnosticKind::MethodAlreadyDefined);
        }
        let erased = |index| {
            vlie_inference_bodies::erased_parameter_names(cx.db(), cx.view(), class, class, index)
        };
        (erased(a)? == erased(b)?).then_some(DiagnosticKind::NameClashSameErasure)
    }
}

/// A method or constructor's signature as written, without its name: its
/// type parameters' bounds and its parameter types, each type parameter
/// named by its position. Type annotations and explicit receiver parameters
/// do not contribute, and bounds are compared without regard to their order
/// (JLS 8.4.2, 8.4.4).
pub fn written_signature(method: &SyntaxNode, cx: &SemanticContext<'_>) -> Option<String> {
    let params = method
        .children()
        .find(|c| c.kind() == SyntaxKind::PARAM_LIST)?;
    let type_params = method
        .children()
        .find(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST);
    let names: Vec<String> = type_params
        .iter()
        .flat_map(|list| list.children())
        .filter(|p| p.kind() == SyntaxKind::TYPE_PARAM)
        .filter_map(|p| p.children().find(|c| c.kind() == SyntaxKind::NAME))
        .filter_map(|n| ident_text(&n))
        .collect();
    let mut positions = FxHashMap::default();
    for (index, name) in names.iter().enumerate() {
        positions.entry(name.as_str()).or_insert(index);
    }
    let bounds = type_params
        .as_ref()
        .map(|list| type_parameter_bounds(list, &positions, cx))
        .unwrap_or_default();
    Some(format!(
        "{bounds}({})",
        parameter_types_text(&params, &positions)
    ))
}

fn type_parameter_bounds(
    list: &SyntaxNode,
    positions: &FxHashMap<&str, usize>,
    cx: &SemanticContext<'_>,
) -> String {
    let mut parameters = Vec::new();
    for parameter in list
        .children()
        .filter(|n| n.kind() == SyntaxKind::TYPE_PARAM)
    {
        let name = parameter
            .children()
            .find(|n| n.kind() == SyntaxKind::NAME)
            .map(|n| renamed_text(&n, positions))
            .unwrap_or_default();
        let bounds: Vec<_> = parameter
            .children()
            .find(|n| n.kind() == SyntaxKind::TYPE_BOUND)
            .into_iter()
            .flat_map(|bound| bound.children())
            .collect();
        let mut written: Vec<_> = bounds.iter().map(|b| renamed_text(b, positions)).collect();
        if matches!(written.as_slice(), [name] if name == "Object" || name == "java.lang.Object")
            && let Some(bound) = bounds.first()
            && cx
                .resolve_type_ref_at(bound, &vlie_item_tree::java_type_ref(bound))
                .is_some_and(|id| id.is(cx.db(), vlie_salsa::WellKnownType::JavaLangObject))
        {
            written.clear();
        }
        written.sort_unstable();
        parameters.push(format!("{name}:{}", written.join("&")));
    }
    format!("<{}>", parameters.join(","))
}

fn parameter_types_text(params: &SyntaxNode, type_params: &FxHashMap<&str, usize>) -> String {
    params
        .children()
        .filter(|c| c.kind() == SyntaxKind::PARAM)
        .filter(|p| {
            !p.children_with_tokens()
                .any(|e| e.kind() == SyntaxKind::THIS_KW)
        })
        .map(|p| {
            let mut text = String::new();
            for element in p.children_with_tokens() {
                match element.kind() {
                    SyntaxKind::NAME | SyntaxKind::MODIFIER_LIST | SyntaxKind::ANNOTATION => {}
                    SyntaxKind::ELLIPSIS => text.push_str("[]"),
                    k if k.is_trivia() => {}
                    _ => match element {
                        rowan::NodeOrToken::Node(node) => {
                            text.push_str(&renamed_text(&node, type_params));
                        }
                        rowan::NodeOrToken::Token(token) => text.push_str(token.text()),
                    },
                }
            }
            text
        })
        .collect::<Vec<_>>()
        .join(",")
}

fn renamed_text(node: &SyntaxNode, type_params: &FxHashMap<&str, usize>) -> String {
    let mut text = String::new();
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(n) if n.kind() == SyntaxKind::ANNOTATION => {
                walk.skip_subtree();
            }
            rowan::NodeOrToken::Token(t) if !t.kind().is_trivia() => {
                if t.kind() == SyntaxKind::IDENT
                    && let Some(i) = type_params.get(t.text())
                    && t.parent().as_ref().is_some_and(is_type_parameter_name)
                {
                    let _ = write!(text, "#{i}");
                } else {
                    text.push_str(t.text());
                }
            }
            _ => {}
        }
    }
    text
}

fn is_type_parameter_name(node: &SyntaxNode) -> bool {
    match node.kind() {
        SyntaxKind::NAME => node
            .parent()
            .is_some_and(|p| p.kind() == SyntaxKind::TYPE_PARAM),
        SyntaxKind::CLASS_TYPE => true,
        SyntaxKind::NAME_REF => node.parent().is_some_and(|p| {
            p.kind() == SyntaxKind::CLASS_TYPE
                && p.children()
                    .find(|n| n.kind() == SyntaxKind::NAME_REF)
                    .as_ref()
                    == Some(node)
        }),
        _ => false,
    }
}
