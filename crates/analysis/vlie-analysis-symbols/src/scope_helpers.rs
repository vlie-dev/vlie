// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Lexical scope, class-header, module-directive syntax, and availability
//! helpers shared across navigation, JPMS, and semantic analysis.

use smol_str::SmolStr;
use vlie_item_tree::TypeRef;
use vlie_name_resolution::FileImportMap;
use vlie_parse_queries::SyntaxNode;
use vlie_salsa::{AvailabilityLevel, Db, FileId, SourceFile, TypeId};
use vlie_syntax_kind::SyntaxKind;

use crate::annotation_syntax::nameref_ident;

/// Whether the file belongs to a test compilation in the project model.
/// Files without a known compilation count as production sources.
pub fn is_test_source(db: &dyn Db, file: SourceFile) -> bool {
    vlie_salsa::is_test_source(db, file.file_id(db))
}

/// Select the file's effective availability outside Salsa. Full-parse execution
/// records slow observations even if another feature forced the query first.
pub fn file_availability(
    db: &dyn Db,
    file: SourceFile,
    level: AvailabilityLevel,
) -> AvailabilityLevel {
    if level <= AvailabilityLevel::OpenFilesParsed
        || vlie_salsa::is_source_path_file(db, file.file_id(db))
    {
        return level;
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    if parse.errors.len() >= vlie_parse_queries::MAX_ERRORS_PER_FILE
        || db
            .full_parse_observations()
            .is_slow(file.file_id(db), file.content_hash(db))
    {
        AvailabilityLevel::OpenFilesParsed
    } else {
        level
    }
}

/// The directive keyword and its operands, each operand as its segments with
/// their ranges.
pub fn directive_operand_segments(
    node: &SyntaxNode,
) -> (Option<SmolStr>, Vec<Vec<(SmolStr, rowan::TextRange)>>) {
    let mut keyword: Option<SmolStr> = None;
    let mut operands: Vec<Vec<(SmolStr, rowan::TextRange)>> = Vec::new();
    let mut current: Vec<(SmolStr, rowan::TextRange)> = Vec::new();
    for child in node.children_with_tokens() {
        if let Some(t) = child.as_token() {
            if t.kind() == SyntaxKind::IDENT || t.kind() == SyntaxKind::COMMA {
                if keyword.is_none() && t.kind() == SyntaxKind::IDENT {
                    keyword = Some(SmolStr::new(t.text()));
                }
                if !current.is_empty() {
                    operands.push(std::mem::take(&mut current));
                }
            }
        } else if let Some(n) = child.as_node()
            && n.kind() == SyntaxKind::NAME_REF
            && let Some(id) = nameref_ident(n)
        {
            current.push((id, n.text_range()));
        }
    }
    if !current.is_empty() {
        operands.push(current);
    }
    (keyword, operands)
}

/// Whether `kind` is a Java class, interface, enum or record declaration.
pub fn is_java_type_decl(kind: SyntaxKind) -> bool {
    matches!(
        kind,
        SyntaxKind::CLASS_DECL
            | SyntaxKind::INTERFACE_DECL
            | SyntaxKind::ENUM_DECL
            | SyntaxKind::RECORD_DECL
    )
}

/// The simple name of a type declaration CST node (`CLASS_DECL`, etc.).
pub fn decl_simple_name(decl: &SyntaxNode) -> Option<SmolStr> {
    decl.children()
        .find(|c| c.kind() == SyntaxKind::NAME)
        .and_then(|n| {
            n.children_with_tokens()
                .filter_map(|e| e.into_token())
                .filter(|t| t.kind() == SyntaxKind::IDENT)
                .last()
                .map(|t| SmolStr::new(vlie_parse_queries::identifier_name(t.text())))
        })
}

/// Whether `node`, held by the child `part` of the type declaration `class`,
/// is written in the class's header, where the member types the class
/// declares or inherits are not in scope.
pub fn written_in_header(class: &SyntaxNode, part: &SyntaxNode, node: &SyntaxNode) -> bool {
    match part.kind() {
        SyntaxKind::MODIFIER_LIST | SyntaxKind::KT_MODIFIER_LIST => {
            crate::navigation::is_type_declaration(class.kind())
        }
        SyntaxKind::SUPER_CLASS
        | SyntaxKind::EXTENDS_LIST
        | SyntaxKind::IMPLEMENTS_LIST
        | SyntaxKind::PERMITS_LIST
        | SyntaxKind::KT_TYPE_PARAM_LIST
        | SyntaxKind::KT_TYPE_CONSTRAINT_LIST => true,
        SyntaxKind::TYPE_PARAM_LIST => is_java_type_decl(class.kind()),
        SyntaxKind::KT_SUPER_TYPE_LIST => node.ancestors().take_while(|a| a != part).any(|a| {
            matches!(
                a.kind(),
                SyntaxKind::KT_USER_TYPE
                    | SyntaxKind::KT_NULLABLE_TYPE
                    | SyntaxKind::KT_FUNCTION_TYPE
            ) && a
                .parent()
                .is_some_and(|p| p.kind() == SyntaxKind::KT_DELEGATION_SPECIFIER)
        }),
        _ => false,
    }
}

/// The declaration whose header contains this type reference.
pub fn class_header_at(node: &SyntaxNode) -> Option<SyntaxNode> {
    let mut part = node.clone();
    for class in node.ancestors().skip(1) {
        if crate::navigation::is_type_declaration(class.kind())
            && written_in_header(&class, &part, node)
        {
            return Some(class);
        }
        part = class;
    }
    None
}

/// `node` and its ancestors, nearest first, without the declarations whose
/// header holds `node` ([`written_in_header`]).
pub fn scope_ancestors(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    let written = node.clone();
    let mut part: Option<SyntaxNode> = None;
    node.ancestors().filter(move |a| {
        part.replace(a.clone())
            .is_none_or(|part| !written_in_header(a, &part, &written))
    })
}

/// The type declarations whose members are in scope at `node`, innermost
/// first: those around it, `node` itself included, except the one whose
/// header holds it ([`written_in_header`]).
pub fn classes_in_scope(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    scope_ancestors(node).filter(|node| crate::navigation::is_type_declaration(node.kind()))
}

/// The Kotlin class whose header owns `node`, with its full declaration path.
pub fn header_class_id<'db>(
    db: &'db dyn Db,
    imports: &FileImportMap<'db>,
    node: &SyntaxNode,
    enclosing: &[SmolStr],
) -> Option<TypeId<'db>> {
    if !imports.language.is_kotlin() {
        return None;
    }
    let name = crate::navigation::type_name(&class_header_at(node)?)?;
    let mut path = enclosing.to_vec();
    path.push(name);
    Some(vlie_name_resolution::class_on_path(db, imports, &path))
}

/// Whether `name`, written at `node`, is a type parameter of a class whose
/// header holds `node`.
pub fn is_header_type_parameter(node: &SyntaxNode, name: &str) -> bool {
    let mut part: Option<SyntaxNode> = None;
    node.ancestors().any(|class| {
        part.replace(class.clone()).is_some_and(|part| {
            !matches!(
                part.kind(),
                SyntaxKind::MODIFIER_LIST | SyntaxKind::KT_MODIFIER_LIST
            ) && written_in_header(&class, &part, node)
                && crate::navigation::type_parameters(&class).any(|param| {
                    crate::navigation::header_name(&param).is_some_and(|param| {
                        vlie_parse_queries::identifier_name(param.text()) == name
                    })
                })
        })
    })
}

/// The names of `node`'s enclosing type declarations, outermost-first — the
/// class path a simple type name written at `node` is resolved against.
pub fn enclosing_class_path(db: &dyn Db, file: FileId, node: &SyntaxNode) -> Vec<SmolStr> {
    let mut path: Vec<SmolStr> = classes_in_scope(node)
        .filter_map(|a| {
            if a.kind() == SyntaxKind::CLASS_DECL
                && !a
                    .children_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::CLASS_KW)
            {
                let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
                if let [vlie_item_tree::Item::Class(class)] = tree.items.as_ref()
                    && class
                        .modifiers
                        .contains(vlie_item_tree::Modifiers::IMPLICIT)
                {
                    return class.name.as_ref().map(|n| SmolStr::new(n.as_str()));
                }
            }
            crate::navigation::type_name(&a)
        })
        .collect();
    path.reverse();
    path
}

fn has_kt_modifier(decl: &SyntaxNode, modifier: &str) -> bool {
    decl.children()
        .find(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        .is_some_and(|list| {
            list.children_with_tokens()
                .filter_map(|e| e.into_token())
                .any(|token| token.text() == modifier)
        })
}

/// A non-inner member classifier has no binding for the type parameters of
/// the enclosing classifier. Local classes and inner classes capture them.
pub fn is_non_capturing_member(decl: &SyntaxNode) -> bool {
    matches!(
        decl.kind(),
        SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
    ) && decl
        .parent()
        .is_some_and(|parent| parent.kind() == SyntaxKind::KT_CLASS_BODY)
        && !has_kt_modifier(decl, "inner")
}

/// The names of a Kotlin declaration's own type parameters in declaration order.
pub fn own_type_param_names(decl: &SyntaxNode) -> impl Iterator<Item = SmolStr> + use<> {
    decl.children()
        .filter(|child| child.kind() == SyntaxKind::KT_TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|param| param.kind() == SyntaxKind::KT_TYPE_PARAM)
        .filter_map(|param| {
            let name = param
                .children()
                .find(|child| child.kind() == SyntaxKind::KT_NAME)?;
            name.children_with_tokens()
                .filter_map(|element| element.into_token())
                .find(|token| token.kind() == SyntaxKind::IDENT)
                .map(|token| SmolStr::new(vlie_parse_queries::identifier_name(token.text())))
        })
}

/// The enclosing declarations whose type parameters are in scope at `node`,
/// innermost first.
pub fn type_param_owners(
    node: &SyntaxNode,
) -> impl Iterator<Item = (SyntaxNode, Option<SyntaxNode>)> {
    let mut from: Option<SyntaxNode> = None;
    let mut beyond_scope = false;
    node.ancestors()
        .scan((), move |_, decl| {
            if beyond_scope {
                return None;
            }
            beyond_scope =
                is_non_capturing_member(&decl) || decl.kind() == SyntaxKind::KT_TYPEALIAS_DECL;
            let via = from.replace(decl.clone());
            Some((decl, via))
        })
        .filter(|(decl, _)| decl.kind().owns_type_param_list())
        .inspect(|_| crate::counters::TYPE_PARAM_OWNERS.incr())
}

/// All Kotlin type-parameter names visible at this position, nearest owner first.
pub fn type_param_names_in_scope(node: &SyntaxNode) -> impl Iterator<Item = SmolStr> {
    type_param_owners(node)
        .filter(|(decl, via)| {
            !matches!(
                decl.kind(),
                SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
            ) || !via
                .as_ref()
                .is_some_and(|child| child.kind() == SyntaxKind::KT_MODIFIER_LIST)
        })
        .flat_map(|(decl, _)| own_type_param_names(&decl))
}

/// Whether a declaration enclosing `node`, a class, interface, record,
/// method or constructor, declares a type parameter `name` whose scope holds
/// `node`: the declaration's type parameters, signature and body, and never
/// its own modifiers, which come before its type parameters (JLS 6.3).
pub fn type_parameter_in_scope(node: &SyntaxNode, name: &str) -> bool {
    type_param_owners(node).any(|(decl, via)| {
        let in_modifiers = via
            .as_ref()
            .is_some_and(|f| f.kind() == SyntaxKind::MODIFIER_LIST);
        !in_modifiers && type_parameter_declaration(&decl, name).is_some()
    })
}

/// The type parameter of `decl` with the given name, if declared there.
pub fn type_parameter_declaration(decl: &SyntaxNode, name: &str) -> Option<SyntaxNode> {
    decl.children()
        .filter(|c| c.kind() == SyntaxKind::TYPE_PARAM_LIST)
        .flat_map(|list| list.children())
        .filter(|p| p.kind() == SyntaxKind::TYPE_PARAM)
        .find(|p| decl_simple_name(p).is_some_and(|n| n == name))
}

/// A Kotlin type parameter shadows aliases and classifiers in its scope.
pub fn kotlin_type_parameter_at(node: &SyntaxNode, tr: &TypeRef) -> bool {
    let mut ty = tr.unannotated();
    while let TypeRef::DefinitelyNonNull(inner) = ty {
        ty = inner.unannotated();
    }
    let TypeRef::Named {
        qualifier, name, ..
    } = ty
    else {
        return false;
    };
    qualifier.is_empty()
        && type_param_names_in_scope(node).any(|param| param.as_str() == name.as_str())
}
