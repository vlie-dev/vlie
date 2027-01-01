// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Shared semantic lookup for source references.

use rowan::{TextRange, TextSize};
use vlie_hir_queries::{DefKind, ExprId, FunctionLoc};
use vlie_parse_queries::ast::java::CallExpr;
use vlie_parse_queries::{AstNode, SyntaxNode, SyntaxToken};
use vlie_salsa::{AvailabilityLevel, Db, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use super::declarations::{body_class_member_declared_here, header_parameter_declared_here};
use super::qualified::in_header;
use super::{
    declared_here, def_name, file_bodies, header_name, imported_member, in_annotation,
    is_type_declaration, names, same_name, source_type, type_parameters, view_of,
};

/// The symbol the name at `offset` declares or names, or the function the
/// Kotlin operator there calls: the first of [`symbols_at`], for a feature
/// that shows one.
pub fn symbol_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<DefKind<'db>> {
    symbols_at(db, file, offset).into_iter().next()
}

/// The symbols the name at `offset` declares or names, or the function the
/// Kotlin operator there calls, which go to definition, find references,
/// highlights and the call hierarchy all start from (REQ-9929). A name has
/// one symbol, except the target of a Kotlin `++`, `--` or compound
/// assignment to the property of a Java getter, which names the getter and
/// then the setter (REQ-9971).
pub fn symbols_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Vec<DefKind<'db>> {
    lookup_symbols(db, file, offset, false)
}

/// The symbols the name at `offset` declares or names, as [`symbols_at`]
/// lists them, whatever operator touches the name: what an editor renames
/// there.
pub fn named_symbols_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Vec<DefKind<'db>> {
    symbols_with(db, db.availability(), file, false, |root| {
        identifier_at(root, offset)
    })
}

/// The constructor that a `this(...)` or `super(...)` delegation keyword at
/// `offset` resolves to, if unambiguous.
pub fn delegation_symbol_at<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
) -> Option<DefKind<'db>> {
    symbols_with(db, db.availability(), file, false, |root| {
        delegation_at(root, offset)
    })
    .into_iter()
    .next()
}

/// [`symbols_at`], or with `overloads` what go to definition leads to: a call
/// that selects no overload names every candidate, and the `this` or `super`
/// of a constructor delegation names its constructor.
pub fn lookup_symbols<'db>(
    db: &'db VlieDatabase,
    file: SourceFile,
    offset: TextSize,
    overloads: bool,
) -> Vec<DefKind<'db>> {
    symbols_with(db, db.availability(), file, overloads, |root| {
        use_at(root, offset).or_else(|| {
            if overloads {
                delegation_at(root, offset)
            } else {
                None
            }
        })
    })
}

/// [`symbol_at`] with what `level` allows, for a caller inside a tracked
/// query, which can't read the level of the database.
pub fn symbol_at_level<'db>(
    db: &'db dyn Db,
    level: AvailabilityLevel,
    file: SourceFile,
    offset: TextSize,
) -> Option<DefKind<'db>> {
    symbols_with(db, level, file, false, |root| use_at(root, offset))
        .into_iter()
        .next()
}

/// The symbols of the token that `find` selects in the tree of `file`, with
/// what `level` allows: declarations and headers from `FullyParsed`, and
/// names in bodies at `FullSemantic`.
fn symbols_with<'db>(
    db: &'db dyn Db,
    level: AvailabilityLevel,
    file: SourceFile,
    overloads: bool,
    find: impl FnOnce(&SyntaxNode) -> Option<SyntaxToken>,
) -> Vec<DefKind<'db>> {
    if level < AvailabilityLevel::FullyParsed {
        return Vec::new();
    }
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    let Some(token) = find(&root) else {
        return Vec::new();
    };
    if is_delegate_by(&token) {
        return if level == AvailabilityLevel::FullSemantic {
            delegate_in_body(db, file, &token).into_iter().collect()
        } else {
            Vec::new()
        };
    }
    let lookup = if overloads {
        BodyLookup::Overloads
    } else {
        BodyLookup::Declared
    };
    if crate::spelling::is_operator_use(&token) {
        // An operator names only the functions its expression calls.
        return if level == AvailabilityLevel::FullSemantic {
            in_body(db, file, &token, lookup)
        } else {
            Vec::new()
        };
    }
    // A Kotlin `val` parameter is a constructor parameter too, and the
    // property it declares is the symbol a user means at its name. A local
    // is never a declaration node's name, so the declarations, found from
    // the file's spans, come before the locals, whose search walks every
    // body of the file (BUG-0906).
    let declared = declaration_symbol(db, file, &token).or_else(|| in_annotation(db, file, &token));
    if let Some(symbol) = declared {
        return vec![symbol];
    }
    if file.language(db).is_kotlin()
        && let Some(alias @ DefKind::TypeAlias(_)) = in_header(db, file, &token)
    {
        return vec![alias];
    }
    if level == AvailabilityLevel::FullSemantic {
        let symbols = in_body(db, file, &token, lookup);
        if !symbols.is_empty() {
            return symbols;
        }
    }
    class_type_parameter(db, file, &token)
        .or_else(|| in_header(db, file, &token))
        .or_else(|| imported_member(db, file, &token, false))
        .into_iter()
        .collect()
}

/// The range of the name or the Kotlin operator at `offset`, which a go-to
/// link starts from (SPC-0280).
pub fn name_at(db: &dyn Db, file: SourceFile, offset: TextSize) -> Option<TextRange> {
    let parse = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(parse.green().clone());
    use_at(&root, offset)
        .filter(|token| !constructor_keyword(token))
        .or_else(|| delegation_at(&root, offset))
        .map(|token| token.text_range())
}

/// The token at `offset` that can use a symbol: an identifier, or a Kotlin
/// operator that can call a function by convention. Where the two touch, as
/// in `a+b`, the one that starts at `offset` comes first, so the start of
/// every range that find references reports selects its own token.
pub fn use_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    token_that(root, offset, |token| {
        token.kind() == SyntaxKind::IDENT
            || crate::spelling::is_operator_use(token)
            || is_delegate_by(token)
    })
}

/// Whether `token` is the `by` of a delegated property, which calls the
/// delegate's accessor operators.
fn is_delegate_by(token: &SyntaxToken) -> bool {
    token.parent().is_some_and(|node| {
        node.kind() == SyntaxKind::KT_PROPERTY_DELEGATE
            && node
                .children_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|child| !child.kind().is_trivia())
                .as_ref()
                == Some(token)
    })
}

/// The function that the `by` at `token` reads the property with, `getValue`,
/// or else the first other one it calls.
fn delegate_in_body<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let view = view_of(db, file);
    file_bodies(db, file).into_iter().find_map(|func| {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        let site = body.source_map.convention_sites().iter().find(|site| {
            site.kind == vlie_hir_queries::ConventionSiteKind::Delegate
                && site.file_range(body_base) == token.text_range()
        })?;
        let inference = vlie_inference_bodies::inference(db, func);
        let mut called = crate::spelling::convention_resolutions(db, view, &inference, site);
        let get_value = called.iter().position(|symbol| {
            def_name(db, view.declared(), symbol).as_deref() == Some("getValue")
        });
        (!called.is_empty()).then(|| called.swap_remove(get_value.unwrap_or(0)))
    })
}

/// The identifier at `offset`, the one after it when two touch.
pub fn identifier_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    token_that(root, offset, |token| token.kind() == SyntaxKind::IDENT)
}

/// The token at `offset` that `matches`, the one after it when two do.
pub(super) fn token_that(
    root: &SyntaxNode,
    offset: TextSize,
    matches: impl Fn(&SyntaxToken) -> bool,
) -> Option<SyntaxToken> {
    let at = vlie_parse_queries::positioning::token_at_offset(root, offset);
    at.clone()
        .right_biased()
        .filter(&matches)
        .or_else(|| at.left_biased().filter(&matches))
}

/// A constructor delegation keyword in callee position.
fn delegation_at(root: &SyntaxNode, offset: TextSize) -> Option<SyntaxToken> {
    let at = vlie_parse_queries::positioning::token_at_offset(root, offset);
    let is_delegation = |token: &SyntaxToken| {
        let Some(parent) = token.parent() else {
            return false;
        };
        match token.kind() {
            SyntaxKind::KT_THIS_KW | SyntaxKind::KT_SUPER_KW => {
                parent.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL
            }
            // The keyword stands in the call or in an expression of its own.
            SyntaxKind::THIS_KW | SyntaxKind::SUPER_KW => parent
                .ancestors()
                .take(2)
                .any(|call| invokes_constructor(&call, token)),
            _ => false,
        }
    };
    at.clone()
        .right_biased()
        .filter(is_delegation)
        .or_else(|| at.left_biased().filter(is_delegation))
}

/// Whether `keyword` is that of the Java constructor invocation `call`.
fn invokes_constructor(call: &SyntaxNode, keyword: &SyntaxToken) -> bool {
    CallExpr::cast(call.clone())
        .and_then(|call| call.constructor_invocation_keyword())
        .is_some_and(|found| found == *keyword)
}

/// The contextual constructor keyword is a navigation anchor, without
/// spelling an identifier that can be renamed.
pub fn constructor_keyword(token: &SyntaxToken) -> bool {
    token.text() == "constructor"
        && token.parent().is_some_and(|node| {
            matches!(
                node.kind(),
                SyntaxKind::KT_PRIMARY_CONSTRUCTOR | SyntaxKind::KT_SECONDARY_CONSTRUCTOR
            )
        })
}

/// The local variable or parameter whose own name `token` is. A record
/// component is declared by its record, not by the compact constructor that
/// takes it as a parameter.
fn local_declared_here<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let range = token.text_range();
    let mut best = None;
    for func in file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        // A binding lowered from a raw token, such as a for-each variable,
        // has no syntax pointer, only the range of its name.
        if let Some((binding, _)) =
            body.source_map
                .binding_name_ranges_at(body_base)
                .find(|(binding, name)| {
                    !body.source_map.is_record_component(*binding)
                        && name.contains_range(range)
                        && names(token, &body.body.bindings[*binding].name)
                })
        {
            return Some(DefKind::Local {
                body_owner: func,
                binding,
            });
        }
        for (binding, ptr) in body.source_map.binding_source_entries() {
            let Some(ptr) = ptr else { continue };
            if !ptr.file_range(body_base).contains_range(range)
                || body.source_map.is_record_component(binding)
                || !names(token, &body.body.bindings[binding].name)
            {
                continue;
            }
            if best
                .as_ref()
                .is_none_or(|(best_range, _, _, _): &(TextRange, _, _, _)| {
                    ptr.file_range(body_base).len() < best_range.len()
                })
            {
                best = Some((
                    ptr.file_range(body_base),
                    ptr.clone(),
                    body_base,
                    DefKind::Local {
                        body_owner: func,
                        binding,
                    },
                ));
            }
        }
    }
    let (_, declarator, body_base, kind) = best?;
    // The binding's syntax covers its type and initializer too: only its
    // first identifier with the name is the declared name. The pointer
    // names the node, where the range alone can cover just a token, as a
    // Kotlin destructuring component's does.
    let source = vlie_parse_queries::queries::full_cst(db, file);
    let root = SyntaxNode::new_root(source.green().clone());
    let spellings = crate::spelling::Spellings::of(db, &kind)?;
    let declared = declarator.node_in_file(&root, body_base).and_then(|node| {
        crate::spelling::name_token(&node, &spellings, crate::spelling::NameRole::Declaration)
    })?;
    (declared.text_range() == range).then_some(kind)
}

/// The class type parameter `token` declares or names as a type: the
/// nearest declaration around it that declares a type parameter of its
/// name decides, so a method's own parameter hides a class's. A method's
/// type parameter has no symbol, because `DefKind::TypeParam` names only a
/// class's.
fn class_type_parameter<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    let declares = token.parent_ancestors().any(|n| {
        matches!(n.kind(), SyntaxKind::TYPE_PARAM | SyntaxKind::KT_TYPE_PARAM)
            && header_name(&n).is_some_and(|name| name == *token)
    });
    let names_a_type = token
        .parent_ancestors()
        .find(|n| matches!(n.kind(), SyntaxKind::CLASS_TYPE | SyntaxKind::KT_USER_TYPE))
        .is_some_and(|reference| {
            // Only a simple name, never `Outer.T`, can name a type parameter.
            reference
                .descendants_with_tokens()
                .filter_map(rowan::NodeOrToken::into_token)
                .find(|t| t.kind() == SyntaxKind::IDENT)
                .is_some_and(|first| first == *token)
                && !reference
                    .descendants_with_tokens()
                    .any(|t| t.kind() == SyntaxKind::DOT)
        });
    if !declares && !names_a_type {
        return None;
    }
    for scope in token.parent_ancestors() {
        let Some(index) = type_parameters(&scope)
            .position(|p| header_name(&p).is_some_and(|name| same_name(&name, token)))
        else {
            continue;
        };
        if !is_type_declaration(scope.kind()) {
            return None;
        }
        let owner = source_type(db, file, &scope)?;
        return Some(DefKind::TypeParam {
            owner,
            index: u16::try_from(index).ok()?,
        });
    }
    None
}

/// Which inference symbols a body lookup returns.
#[derive(Copy, Clone)]
enum BodyLookup {
    /// What the name resolves to, in the declared view.
    Declared,
    /// The candidates of a call that selects none of them, or else what
    /// [`BodyLookup::Declared`] returns.
    Overloads,
    /// What the name resolves to, in the caller's analysis view.
    Projected,
}

/// The inferred symbol in the caller's analysis view, for rendering its
/// signature with the projected JVM name and parameters.
pub fn projected_in_body<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    in_body(db, file, token, BodyLookup::Projected)
        .into_iter()
        .next()
}

/// The definitions inference recorded for the innermost expression around
/// `token` that `token` names, in the body that holds it, as `lookup` selects
/// them.
fn in_body<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
    lookup: BodyLookup,
) -> Vec<DefKind<'db>> {
    let range = token.text_range();
    let mut best: Option<(TextRange, FunctionLoc<'_>, ExprId<'_>)> = None;
    for func in file_bodies(db, file) {
        let body = vlie_hir_queries::function_body(db, func);
        let body_base = vlie_hir_queries::body_base_offset(db, func);
        for (ptr, &expr) in body.source_map.expr_sources() {
            if ptr.file_range(body_base).contains_range(range)
                && best
                    .as_ref()
                    .is_none_or(|(r, _, _)| ptr.file_range(body_base).len() < r.len())
            {
                best = Some((ptr.file_range(body_base), func, expr));
            }
        }
    }
    let mut found = Vec::new();
    let (Some((_, func, _)), Some(root)) = (best, token.parent_ancestors().last()) else {
        return found;
    };
    let body = vlie_hir_queries::function_body(db, func);
    let body_base = vlie_hir_queries::body_base_offset(db, func);
    let inference = vlie_inference_bodies::inference(db, func);
    let view = view_of(db, file);
    let mut around: Vec<_> = body
        .source_map
        .expr_sources()
        .filter(|(ptr, _)| ptr.file_range(body_base).contains_range(range))
        .map(|(ptr, &expr)| (ptr.clone(), expr))
        .collect();
    around.sort_by_key(|(ptr, expr)| {
        let range = ptr.file_range(body_base);
        (range.len(), range.start(), *expr)
    });
    // A label names a parameter of the call around it and nothing else.
    if crate::argument_labels::is_label(token) {
        return around
            .iter()
            .flat_map(|&(_, expr)| {
                crate::argument_labels::call_labels(
                    db, view, &body, &inference, expr, &root, body_base,
                )
            })
            .find(|(label, _)| label == token)
            .map(|(_, symbol)| symbol)
            .into_iter()
            .collect();
    }
    for (ptr, expr) in around {
        let Some(node) = ptr.node_in_file(&root, body_base) else {
            continue;
        };
        let resolved = crate::spelling::raw_resolutions(&body.body, &inference, expr);
        if let Some((alias, used)) =
            crate::spelling::expression_alias(db, file, func, &body.body, &resolved, expr, || {
                Some(node.clone())
            })
            && used == *token
        {
            return vec![alias];
        }
        // Only the definition the token names, picked as find references
        // picks it (ADR-0463): a call's resolution is the callee's, a click
        // on an argument isn't the callee, and a `new` expression names its
        // constructor.
        let names_token = |symbol: &DefKind<'db>| {
            if matches!(symbol, DefKind::Constructor(_))
                && (invokes_constructor(&node, token)
                    || matches!(
                        token.kind(),
                        SyntaxKind::KT_THIS_KW | SyntaxKind::KT_SUPER_KW
                    ) && node.kind() == SyntaxKind::KT_CONSTRUCTOR_DELEGATION_CALL)
            {
                return true;
            }
            crate::spelling::Spellings::of_in(db, view.declared(), symbol)
                .and_then(|spellings| crate::spelling::use_token(&node, &spellings))
                .is_some_and(|used| used.token() == token)
        };
        // Whether the token is the operator that calls `symbol`, which an
        // operand spelled like the function isn't.
        let called_by_token = |symbol: &DefKind<'db>| {
            crate::spelling::Spellings::of_in(db, view.declared(), symbol)
                .and_then(|spellings| crate::spelling::operator_use(&node, &spellings))
                .is_some_and(|operator| operator == *token)
        };
        // The symbols among `resolved` that `names` accepts, each once, as
        // `lookup` returns them.
        let named_here = |resolved: Vec<DefKind<'db>>, names: &dyn Fn(&DefKind<'db>) -> bool| {
            let mut named = Vec::new();
            for raw in resolved {
                let symbol = crate::spelling::declared(db, view, &raw);
                if !names(&symbol) {
                    continue;
                }
                let shown = if matches!(lookup, BodyLookup::Projected) {
                    raw
                } else {
                    symbol
                };
                if !named.contains(&shown) {
                    named.push(shown);
                }
            }
            named
        };
        if matches!(lookup, BodyLookup::Overloads) {
            // A safe call's candidates are those of the call inside it.
            let call = crate::spelling::naming_expr(&body.body, expr);
            let candidates = inference.call_candidates(call);
            found = named_here(
                candidates.iter().map(|def| def.kind).collect(),
                &names_token,
            );
        }
        if found.is_empty() {
            found = named_here(resolved, &names_token);
        }
        // The `[` of `a[i] += v` calls `get` and then `set`, and leads to the
        // first, which the resolutions above hold.
        if found.is_empty() {
            found = named_here(
                inference
                    .operator_resolutions_of(expr)
                    .map(|def| def.kind)
                    .collect(),
                &called_by_token,
            );
            found.truncate(1);
        }
        if !found.is_empty() {
            break;
        }
    }
    found
}

/// The owned symbol declared by the identifier, independent of editor availability.
pub fn declaration_symbol<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    token: &SyntaxToken,
) -> Option<DefKind<'db>> {
    body_class_member_declared_here(db, file, token)
        .or_else(|| header_parameter_declared_here(db, file, token))
        .or_else(|| declared_here(db, file, token))
        .or_else(|| local_declared_here(db, file, token))
}

#[cfg(test)]
mod tests {
    use super::*;
    use vlie_salsa::TestDb;

    /// The keyword of a constructor invocation leads to its constructor,
    /// whatever stands before it, and the keyword of a method call doesn't.
    #[test]
    fn the_keyword_of_a_constructor_invocation_names_its_constructor() {
        for (call, constructor) in [
            ("this(1);", Some("Sub(int n)")),
            ("<String>this(1);", Some("Sub(int n)")),
            ("outer.super(1);", Some("In(int n)")),
            ("outer.<String>super(1);", Some("In(int n)")),
            ("this.<String>m(1);", None),
            ("super.<String>m(1);", None),
        ] {
            let text = format!(
                "class Outer {{ class In {{ <T> In(int n) {{}} <T> void m(int n) {{}} }} }}\n\
                 class Sub extends Outer.In {{\n    \
                 <T> Sub(int n) {{ new Outer().super(n); }}\n    \
                 Sub(Outer outer) {{ {call} }}\n}}",
            );
            check(&text, call, constructor);
        }
        for call in ["super(1);", "<String>super(1);"] {
            let text = format!(
                "class Base {{ <T> Base(int n) {{}} Base() {{}} }}\n\
                 class Sub extends Base {{ Sub() {{ {call} }} }}",
            );
            check(&text, call, Some("Base(int n)"));
        }
    }

    fn check(text: &str, call: &str, constructor: Option<&str>) {
        let (mut db, file) = TestDb::single_java(text);
        db.seal_workspace();
        let db = db.db();
        let offset = |needle: &str| TextSize::try_from(text.find(needle).unwrap()).unwrap();
        let keyword = if call.contains("super") {
            "super"
        } else {
            "this"
        };
        let at = offset(call) + TextSize::try_from(call.find(keyword).unwrap()).unwrap();
        let expected = constructor.map(|needle| symbol_at(db, file, offset(needle)).unwrap());
        assert!(delegation_symbol_at(db, file, at) == expected, "{call}");
        let definitions: Vec<_> = expected.into_iter().collect();
        assert!(lookup_symbols(db, file, at, true) == definitions, "{call}");
        let name = name_at(db, file, at).map(|range| &text[range]);
        assert_eq!(name, constructor.map(|_| keyword), "{call}");
    }
}
