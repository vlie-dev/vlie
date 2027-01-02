// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Where javac reports the class that a type written in an expression names.

use text_size::TextSize;
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::positioning::significant_range;
use vlie_syntax_kind::SyntaxKind;

use crate::lower::lower_java::kind::is_java_type;
use crate::{ExprId, JavaSites, JavacSite};

/// Records where the class named by each type that `expr` writes is reported.
/// The types are the components of a cast's type, and the one type of an
/// `instanceof`, a class literal, a creation or a constructor reference.
pub(super) fn record_named_classes<'db>(
    sites: &mut JavaSites<'db>,
    root: &SyntaxNode,
    id: ExprId<'db>,
    expr: &SyntaxNode,
) {
    let pattern = || {
        expr.children().find(|c| {
            matches!(
                c.kind(),
                SyntaxKind::TYPE_PATTERN | SyntaxKind::RECORD_PATTERN
            )
        })
    };
    let holder = match expr.kind() {
        SyntaxKind::INSTANCEOF_EXPR => pattern(),
        _ => Some(expr.clone()),
    };
    let Some(holder) = holder else {
        return;
    };
    let named: Box<[_]> = if expr.kind() == SyntaxKind::CAST_EXPR {
        holder
            .children_with_tokens()
            .take_while(|e| e.kind() != SyntaxKind::R_PAREN)
            .filter_map(|e| e.into_node())
            .filter(|c| is_java_type(c.kind()))
            .map(|ty| named_class(root, &ty))
            .collect()
    } else {
        holder
            .children()
            .find(|c| is_type_or_name(c.kind()))
            .map(|ty| named_class(root, &ty))
            .into_iter()
            .collect()
    };
    if named.iter().any(Option::is_some) {
        sites.named_classes.insert(id, named);
    }
}

/// A class literal and a constructor reference can hold the type as the name
/// expression the parser read before it met the `.class` or the `::`.
fn is_type_or_name(kind: SyntaxKind) -> bool {
    is_java_type(kind) || matches!(kind, SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR)
}

/// Where the class that `written` names, or an array's elements have, is
/// reported: over the class type, at javac's tree for its name.
fn named_class(root: &SyntaxNode, written: &SyntaxNode) -> Option<JavacSite> {
    let mut ty = written.clone();
    loop {
        let inner = match ty.kind() {
            SyntaxKind::ARRAY_TYPE | SyntaxKind::NAME_EXPR => {
                ty.children().find(|c| is_java_type(c.kind()))
            }
            _ => None,
        };
        match inner {
            Some(inner) => ty = inner,
            None => break,
        }
    }
    matches!(
        ty.kind(),
        SyntaxKind::CLASS_TYPE | SyntaxKind::NAME_EXPR | SyntaxKind::FIELD_ACCESS_EXPR
    )
    .then(|| JavacSite {
        range: significant_range(root, ty.text_range()),
        at: name_position(root, &ty),
    })
}

/// The position of javac's tree for the name of the class type `ty`, which
/// its type arguments and annotations stand outside of: the `.` before a
/// qualified name's last name, and a simple name itself.
fn name_position(root: &SyntaxNode, ty: &SyntaxNode) -> TextSize {
    let dot = ty
        .children_with_tokens()
        .filter(|e| e.kind() == SyntaxKind::DOT)
        .last()
        .map(|dot| dot.text_range().start());
    dot.unwrap_or_else(|| {
        let name = ty
            .children()
            .find(|c| c.kind() == SyntaxKind::NAME_REF)
            .map_or_else(|| ty.text_range(), |name| name.text_range());
        significant_range(root, name).start()
    })
}
