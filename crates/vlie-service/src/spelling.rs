// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Which symbol a name denotes, and how source spells it (ADR-0463,
//! SPC-0290).
//!
//! [`Spellings`] lists every way source spells one symbol: its own name,
//! the JVM names Java sees a Kotlin member under (ADR-0439), and the
//! property Kotlin uses a Java accessor as. [`name_token`] finds the token
//! in a syntax node that spells it, with one rule per role, [`use_token`]
//! adds the Kotlin operator that calls a function without its name, and
//! [`resolutions`] lists what inference resolved an expression to.
//! Definition, find references, the usage index and rename all read these,
//! so they agree on what every name and operator denotes.

use smol_str::SmolStr;
use vlie_common::SyntaxKind;
use vlie_def::jvm_names::{JvmName, JvmNameKind};
use vlie_hir::{ConventionSite, ConventionSiteKind, DefId, DefKind, ExprId, InferenceResult};
use vlie_parser::{SyntaxNode, SyntaxToken};
pub(crate) use vlie_resolve::operator_functions;
use vlie_resolve::{ConventionName, operator_tokens};
use vlie_salsa::{Db, DeclOrigin};

use crate::navigation::def_name;

/// Every way source spells one symbol.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Spellings {
    /// The name its declaration gives it; a constructor's is its class's.
    own: SmolStr,
    /// The JVM names Java sees a Kotlin source member under.
    projected: Vec<JvmName>,
    /// The properties Kotlin names an accessor by: one for a getter, and for
    /// a setter the one of each getter it can be paired with.
    properties: Vec<SmolStr>,
    /// The Kotlin source name of a bytecode function with a mangled JVM name.
    library_name: Option<SmolStr>,
}

impl Spellings {
    /// The spellings of `symbol`, or `None` for a symbol with no name.
    pub fn of(db: &dyn Db, symbol: &DefKind<'_>) -> Option<Self> {
        Self::of_in(db, vlie_def::ClassViewKey::POOL, symbol)
    }

    /// The spellings of a symbol in the view that resolved its member index.
    pub fn of_in<'db>(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        symbol: &DefKind<'db>,
    ) -> Option<Self> {
        let view = view.declared();
        let own = def_name(db, view, symbol)?;
        let library_name = match symbol {
            DefKind::Function(m) if matches!(m.owner.origin(db), DeclOrigin::Bytecode) => {
                vlie_def::type_decl_in(db, view, m.owner)
                    .kotlin_member(m.index)
                    .and_then(|info| info.function())
                    .map(|f| f.name.clone())
            }
            _ => None,
        };
        // A Kotlin override of a Java accessor keeps the property, and a use
        // of any other Kotlin function by a property's name resolves to none.
        let properties = match symbol {
            DefKind::Function(_) => kotlin_properties(&own),
            _ => Vec::new(),
        };
        Some(Spellings {
            projected: jvm_spellings(db, view, symbol),
            library_name,
            own,
            properties,
        })
    }

    /// The symbol's own name.
    pub fn own(&self) -> &SmolStr {
        &self.own
    }

    /// Every spelling, its own name first, each once.
    pub fn names(&self) -> Vec<SmolStr> {
        let mut names = vec![self.own.clone()];
        let others = self
            .projected
            .iter()
            .map(|jvm| &jvm.name)
            .chain(&self.properties)
            .chain(self.library_name.as_ref());
        for name in others {
            if !names.contains(name) {
                names.push(name.clone());
            }
        }
        names
    }

    /// Whether `text` is one of the spellings.
    pub fn spells(&self, text: &str) -> bool {
        let text = vlie_parser::identifier_name(text);
        self.own == text
            || self.projected.iter().any(|jvm| jvm.name == text)
            || self.names_property(text)
            || self.library_name.as_deref() == Some(text)
    }

    /// Whether Kotlin names the symbol, a Java accessor, as the property
    /// `text`, in backticks or not.
    pub(crate) fn names_property(&self, text: &str) -> bool {
        let text = vlie_parser::identifier_name(text);
        self.properties.iter().any(|property| property == text)
    }

    /// The text the spelling `spelled` at `site` becomes when the symbol is
    /// renamed to `new_name` (REQ-9916): `Some(text)`, `None` for a JVM name
    /// `@JvmName` pins, which keeps its text, or the reason the rename is
    /// refused, for a Java accessor Kotlin uses as a property renamed to a
    /// name that isn't the same accessor's. Any other use, such as the
    /// declaration or a constructor spelled with its class's name, takes the
    /// new name.
    ///
    /// The site decides which spelling the text is, because the text alone
    /// doesn't: `isOpen` is both a Kotlin property and its Java getter, and
    /// both a Java getter and the property Kotlin reads it as.
    pub fn after(
        &self,
        spelled: &str,
        site: UseSite,
        new_name: &str,
    ) -> Result<Option<SmolStr>, &'static str> {
        use vlie_def::jvm_names::{getter_name, kotlin_property_of_java_getter, setter_name};
        let spelled = vlie_parser::identifier_name(spelled);
        match site {
            // Java sees a Kotlin source member only by its JVM names.
            UseSite::Java => match self.projected.iter().find(|jvm| jvm.name == spelled) {
                // An object's `INSTANCE` field keeps its name whatever the
                // object is called.
                Some(jvm) if jvm.kind == JvmNameKind::InstanceField => Ok(None),
                Some(jvm) => Ok((!jvm.pinned).then(|| match jvm.kind {
                    JvmNameKind::Getter => SmolStr::new(getter_name(new_name)),
                    JvmNameKind::Setter => SmolStr::new(setter_name(new_name)),
                    _ => SmolStr::new(new_name),
                })),
                None => Ok(Some(new_name.into())),
            },
            UseSite::Kotlin if self.own == spelled => Ok(Some(new_name.into())),
            // `j.callback(1)` calls the value of the property of
            // `getCallback()`.
            UseSite::KotlinProperty | UseSite::Kotlin => {
                let Some(at) = self.properties.iter().position(|p| p == spelled) else {
                    return Ok(Some(new_name.into()));
                };
                // An accessor stays a property only under a name of the same
                // kind, a getter's or a setter's, and `setShut` then gives
                // `isShut` where `setOpen` gave `isOpen`.
                let getter = kotlin_property_of_java_getter(&self.own).is_some();
                let renamed = kotlin_properties(new_name);
                if getter != kotlin_property_of_java_getter(new_name).is_some() {
                    return Err(NOT_THE_SAME_ACCESSOR);
                }
                renamed
                    .get(at)
                    .map(|property| Some(property.clone()))
                    .ok_or(NOT_THE_SAME_ACCESSOR)
            }
        }
    }
}

/// The rename [`Spellings::after`] refuses, as its error names it.
pub(crate) const NOT_THE_SAME_ACCESSOR: &str =
    "an accessor Kotlin uses as a property to a name that isn't the same kind of accessor";

/// The properties Kotlin names the accessor `method` by, the getter's one or
/// the setter's by each getter it can be paired with, always in one order.
/// Empty for a name that isn't an accessor's.
pub(crate) fn kotlin_properties(method: &str) -> Vec<SmolStr> {
    use vlie_def::jvm_names::{kotlin_properties_of_java_setter, kotlin_property_of_java_getter};
    match kotlin_property_of_java_getter(method) {
        Some(property) => vec![property.into()],
        None => kotlin_properties_of_java_setter(method)
            .into_iter()
            .map(SmolStr::from)
            .collect(),
    }
}

/// Where a use of a symbol stands, which settles the spelling its text
/// names when two spellings share the text.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum UseSite {
    /// A use in a Java file.
    Java,
    /// A Kotlin name read or written as a property, `j.isOpen`, and the
    /// callee of a call of a Java property's value, `j.isCallback(1)`.
    KotlinProperty,
    /// Any other use in a Kotlin file, a call or a declaration included.
    Kotlin,
}

/// The site of the name `token` of `file`. Syntax tells a callee, and
/// inference whether it names a method or the property whose value the call
/// takes, which `isCallback` in `j.isCallback(1)` spells alike.
pub(crate) fn use_site(db: &dyn Db, file: vlie_salsa::SourceFile, token: &SyntaxToken) -> UseSite {
    match UseSite::of(token, file.language(db)) {
        UseSite::Kotlin
            if crate::file_references(db, file).is_property_callee(token.text_range()) =>
        {
            UseSite::KotlinProperty
        }
        site => site,
    }
}

impl UseSite {
    /// The site of the name `token` in a file of `language`, as syntax tells
    /// it: every callee is a [`UseSite::Kotlin`].
    pub fn of(token: &SyntaxToken, language: vlie_salsa::Language) -> Self {
        if language == vlie_salsa::Language::Java {
            return UseSite::Java;
        }
        // The expression the name closes: a bare name, or the member
        // selection whose selected name it is.
        let Some(expr) = token
            .parent_ancestors()
            .find(|n| !matches!(n.kind(), SyntaxKind::KT_NAME | SyntaxKind::KT_NAME_REF))
        else {
            return UseSite::Kotlin;
        };
        if !matches!(
            expr.kind(),
            SyntaxKind::KT_NAME_EXPR | SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
        ) {
            return UseSite::Kotlin;
        }
        // A callee is the first child of its call.
        match expr.parent() {
            Some(call)
                if call.kind() == SyntaxKind::KT_CALL_EXPR
                    && call.first_child().as_ref() == Some(&expr) =>
            {
                UseSite::Kotlin
            }
            Some(reference) if reference.kind() == SyntaxKind::KT_CALLABLE_REF => UseSite::Kotlin,
            _ => UseSite::KotlinProperty,
        }
    }
}

/// Where a name stands in the node [`name_token`] searches.
#[derive(Copy, Clone, Debug, PartialEq, Eq, Hash)]
pub enum NameRole {
    /// An expression that uses the symbol: the name is the last spelling
    /// outside its arguments, type arguments, lambdas and anonymous class
    /// bodies, so `a.m(m)` names `m` at the callee and `new Foo()` names
    /// `Foo`. A Kotlin operator spells the function it calls nowhere, so
    /// `a + h.plus` names no `plus` it resolves to, an infix call names it
    /// between its operands, and a call of a value, `h.v()`, not at all when
    /// it resolves to the value's `invoke`, which
    /// [`convention_resolutions`] finds at the callee.
    Use,
    /// A declarator that declares it: the name is the first spelling
    /// outside its type, modifiers and annotations, so `Foo foo = foo()`
    /// names the first `foo`.
    Declaration,
}

/// The token in `node` that spells the symbol `spellings` lists, in the
/// role `role` gives the node.
pub fn name_token(node: &SyntaxNode, spellings: &Spellings, role: NameRole) -> Option<SyntaxToken> {
    let skipped = |kind: SyntaxKind| match role {
        NameRole::Use => matches!(
            kind,
            SyntaxKind::ARG_LIST
                | SyntaxKind::KT_VALUE_ARG_LIST
                | SyntaxKind::TYPE_ARG_LIST
                | SyntaxKind::KT_TYPE_ARG_LIST
                | SyntaxKind::LAMBDA_EXPR
                | SyntaxKind::KT_LAMBDA_EXPR
                | SyntaxKind::CLASS_BODY
                | SyntaxKind::KT_CLASS_BODY
        ),
        NameRole::Declaration => matches!(
            kind,
            SyntaxKind::CLASS_TYPE
                | SyntaxKind::PRIMITIVE_TYPE
                | SyntaxKind::ARRAY_TYPE
                | SyntaxKind::KT_USER_TYPE
                | SyntaxKind::MODIFIER_LIST
                | SyntaxKind::KT_MODIFIER_LIST
                | SyntaxKind::ANNOTATION
                | SyntaxKind::KT_ANNOTATION
        ),
    };
    if role == NameRole::Use {
        match node.kind() {
            SyntaxKind::KT_BINARY_EXPR
            | SyntaxKind::KT_IN_EXPR
            | SyntaxKind::KT_RANGE_EXPR
            | SyntaxKind::KT_UNARY_EXPR
            | SyntaxKind::KT_POSTFIX_EXPR
            | SyntaxKind::KT_INDEX_EXPR
            | SyntaxKind::KT_WHEN_CONDITION
            | SyntaxKind::KT_ASSIGNMENT_STMT => return None,
            SyntaxKind::KT_INFIX_EXPR => {
                return node
                    .children_with_tokens()
                    .filter_map(rowan::NodeOrToken::into_token)
                    .find(|t| t.kind() == SyntaxKind::IDENT && spellings.spells(t.text()));
            }
            _ => {}
        }
    }
    let is_call = node.kind() == SyntaxKind::KT_CALL_EXPR;
    let mut last = None;
    let mut walk = node.preorder_with_tokens();
    while let Some(event) = walk.next() {
        let rowan::WalkEvent::Enter(element) = event else {
            continue;
        };
        match element {
            rowan::NodeOrToken::Node(child)
                if child != *node && (skipped(child.kind()) || follows_callee(&child)) =>
            {
                walk.skip_subtree();
            }
            rowan::NodeOrToken::Token(t)
                if t.kind() == SyntaxKind::IDENT && spellings.spells(t.text()) =>
            {
                if role == NameRole::Declaration {
                    return Some(t);
                }
                last = Some(t);
            }
            // A Kotlin callee ends the call, so another name after the
            // spelling means the spelling is part of the receiver.
            rowan::NodeOrToken::Token(t) if is_call && t.kind() == SyntaxKind::IDENT => {
                last = None;
            }
            _ => {}
        }
    }
    last
}

/// Whether `node` comes after the callee of a Kotlin call: its arguments, or
/// a trailing lambda with the label and the annotations before it.
fn follows_callee(node: &SyntaxNode) -> bool {
    node.parent()
        .is_some_and(|call| call.kind() == SyntaxKind::KT_CALL_EXPR)
        && node.prev_sibling().is_some()
}

/// How an expression uses a symbol, with the token that does.
#[derive(Clone, Debug, PartialEq, Eq)]
pub enum UseToken {
    /// The name that spells the symbol.
    Name(SyntaxToken),
    /// The Kotlin operator that calls the symbol, a function, by convention
    /// (Kotlin specification, "Operator overloading"): the `+` of `a + b`
    /// for `plus`, the `[` of `a[i]` for `get`.
    Operator(SyntaxToken),
}

impl UseToken {
    /// The token, a name or an operator.
    pub fn token(&self) -> &SyntaxToken {
        match self {
            UseToken::Name(token) | UseToken::Operator(token) => token,
        }
    }
}

/// The token through which the expression `node`, which inference resolved
/// to the symbol `spellings` lists, uses it: the name that spells it, or the
/// operator that calls it.
pub fn use_token(node: &SyntaxNode, spellings: &Spellings) -> Option<UseToken> {
    name_token(node, spellings, NameRole::Use)
        .map(UseToken::Name)
        .or_else(|| operator_use(node, spellings).map(UseToken::Operator))
}

/// The operator of the expression `node` that calls the function `spellings`
/// lists.
pub fn operator_use(node: &SyntaxNode, spellings: &Spellings) -> Option<SyntaxToken> {
    operator_tokens(node).find(|token| {
        operator_functions(token.kind())
            .iter()
            .any(|function| spellings.spells(function.as_str()))
    })
}

/// The operator at `token` when it can call a function by convention: a
/// token of a Kotlin operator expression, never the `<` of a type argument
/// list or the `[` of a collection literal.
pub(crate) fn is_operator_use(token: &SyntaxToken) -> bool {
    token
        .parent()
        .is_some_and(|node| operator_tokens(&node).any(|operator| operator == *token))
}

/// The expression that holds what the name in `expr` denotes: the access or
/// call inside a Kotlin safe call, `k?.size` and `k?.grow()`, whose source is
/// the whole safe call's, and any other expression itself.
pub(crate) fn naming_expr<'db>(body: &vlie_hir::Body<'db>, expr: ExprId<'db>) -> ExprId<'db> {
    match &body.exprs[expr] {
        vlie_hir::Expr::SafeCall { call, .. } => *call,
        _ => expr,
    }
}

/// The alias written at an expression's resolved classifier or constructor.
/// Inference retains the expanded class for type analysis; checking that
/// class here excludes a local or callable that shadows the alias.
pub(crate) fn expression_alias<'db>(
    db: &'db dyn Db,
    file: vlie_salsa::SourceFile,
    func: vlie_hir::FunctionLoc<'db>,
    body: &vlie_hir::Body<'db>,
    symbols: &[DefKind<'db>],
    expr: ExprId<'db>,
    node: impl FnOnce() -> Option<SyntaxNode>,
) -> Option<(DefKind<'db>, SyntaxToken)> {
    use vlie_hir::{ClassRefTarget, Expr};
    if !file.language(db).is_kotlin() {
        return None;
    }
    let expr = naming_expr(body, expr);
    let class = symbols.iter().copied().find_map(|symbol| match symbol {
        DefKind::Type(tid) => Some(tid),
        DefKind::Constructor(member) => Some(member.owner),
        _ => None,
    })?;
    let written = match &body.exprs[expr] {
        Expr::ClassRef(ClassRefTarget::Type(ty)) => ty.clone(),
        Expr::ClassRef(ClassRefTarget::Expr(of)) => expression_type_name(body, *of)?,
        Expr::Path(_) | Expr::FieldAccess { .. } | Expr::Call { .. } => {
            expression_type_name(body, expr)?
        }
        _ => return None,
    };
    let enclosing = vlie_resolve::enclosing_type_ids(db, func);
    let alias = vlie_def::type_alias_in_scope(db, file.file_id(db), &enclosing, &written)?;
    if crate::navigation::alias_class(db, file, alias)? != class {
        return None;
    }
    let vlie_def::TypeRef::Named { name, .. } = written.unannotated() else {
        return None;
    };
    let spelling = Spellings {
        own: name.as_str().into(),
        projected: Vec::new(),
        properties: Vec::new(),
        library_name: None,
    };
    let token = name_token(&node()?, &spelling, NameRole::Use)?;
    Some((crate::navigation::alias_symbol(db, alias), token))
}

/// The uses of `symbol` in the Kotlin `file` by the names its imports give
/// it, `fill` for `import p.pad as fill`, which spell the symbol nowhere.
pub(crate) fn aliased_uses(
    db: &dyn Db,
    file: vlie_salsa::SourceFile,
    symbol: &DefKind<'_>,
) -> Vec<rowan::TextRange> {
    if !file.language(db).is_kotlin() {
        return Vec::new();
    }
    let Some(spellings) = Spellings::of(db, symbol) else {
        return Vec::new();
    };
    let aliases: Vec<Spellings> = vlie_def::queries::item_tree(db, file)
        .imports
        .iter()
        .filter_map(|import| match import {
            vlie_def::ImportItem::Named {
                path,
                alias: Some(alias),
                ..
            } if path
                .last()
                .is_some_and(|name| spellings.spells(name.as_str())) =>
            {
                Some(Spellings {
                    own: alias.as_str().into(),
                    projected: Vec::new(),
                    properties: Vec::new(),
                    library_name: None,
                })
            }
            _ => None,
        })
        .collect();
    if aliases.is_empty() {
        return Vec::new();
    }
    let root = vlie_parser::queries::full_cst(db, file).cst();
    let view = crate::navigation::view_of(db, file);
    let mut uses = Vec::new();
    for func in crate::navigation::file_bodies(db, file) {
        let body = vlie_hir::function_body(db, func);
        let inference = vlie_infer::inference(db, func);
        for (ptr, &expr) in &body.source_map.expr_map {
            if !resolutions(db, view, &body.body, &inference, expr).contains(symbol) {
                continue;
            }
            let Some(node) = ptr.to_node(&root) else {
                continue;
            };
            uses.extend(
                aliases
                    .iter()
                    .filter_map(|alias| name_token(&node, alias, NameRole::Use))
                    .map(|token| token.text_range()),
            );
        }
    }
    uses.sort_by_key(|range| range.start());
    uses.dedup();
    uses
}

/// The written path of a classifier or constructor expression.
fn expression_type_name<'db>(
    body: &vlie_hir::Body<'db>,
    mut expr: ExprId<'db>,
) -> Option<vlie_def::TypeRef> {
    use vlie_hir::Expr;
    let mut reversed = Vec::new();
    loop {
        match &body.exprs[expr] {
            Expr::Path(path) => {
                reversed.extend(
                    path.segments
                        .iter()
                        .rev()
                        .map(|name| vlie_def::Name::new(name.as_str())),
                );
                break;
            }
            Expr::FieldAccess { receiver, name } => {
                reversed.push(vlie_def::Name::new(name.as_str()));
                expr = *receiver;
            }
            Expr::Call {
                receiver,
                method_name,
                ..
            } if reversed.is_empty() => {
                reversed.push(vlie_def::Name::new(method_name.as_str()));
                let Some(receiver) = receiver else {
                    break;
                };
                expr = *receiver;
            }
            _ => return None,
        }
    }
    reversed.reverse();
    let name = reversed.pop()?;
    Some(vlie_def::TypeRef::named(reversed, name))
}

/// What inference resolved the expression `expr` of `body` to, a safe call's
/// being what it accesses or calls: its path, field, method reference and
/// call resolutions, the Java setter an increment or a compound assignment
/// of it calls after the getter, the function an operator calls, the
/// selected constructor, and the type a qualified type name or a class
/// literal names (ADR-0762). Each is the symbol in the declared view, as
/// `crate::symbol::declared_symbol` maps it from `view`, the view of the
/// file whose inference it is, so a Java call of a Kotlin property's
/// accessor resolves to the property (ADR-0679).
pub fn resolutions<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    body: &vlie_hir::Body<'db>,
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> Vec<DefKind<'db>> {
    raw_resolutions(body, inference, expr)
        .iter()
        .map(|symbol| declared(db, view, symbol))
        .collect()
}

/// The symbol a request compares for `symbol` of a body that `view` reads:
/// the declared one, and a class's property for the binding its
/// initialization body sees.
pub(crate) fn declared<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> DefKind<'db> {
    crate::navigation::class_property(db, crate::symbol::declared_symbol(db, view, symbol))
}

/// What [`resolutions`] lists, with the member indices of the caller's
/// analysis view, before navigation normalization.
pub(crate) fn raw_resolutions<'db>(
    body: &vlie_hir::Body<'db>,
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> Vec<DefKind<'db>> {
    let expr = naming_expr(body, expr);
    let path = inference.path_resolutions.get(expr);
    // A bare type name is a path, which records its type already.
    let named = inference
        .type_name(expr)
        .filter(|_| path.is_none())
        .map(|name| DefId::new(DefKind::Type(name.type_id())));
    [
        path,
        inference.field_resolutions.get(expr),
        inference.method_ref_resolution(expr),
        inference.call_resolutions.get(expr),
        inference.update_setter(expr),
        inference.constructor_resolution(expr),
        inference.value_callee(expr),
    ]
    .into_iter()
    .flatten()
    .copied()
    .chain(named)
    .map(|def| def.kind)
    .collect()
}

/// The functions that the Kotlin operator expression `expr` calls beside its
/// [`resolutions`]. No name spells one: only [`operator_use`] finds it.
pub fn operator_resolutions<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    inference: &InferenceResult<'db>,
    expr: ExprId<'db>,
) -> impl Iterator<Item = DefKind<'db>> {
    inference
        .operator_resolutions_of(expr)
        .map(move |def| declared(db, view, &def.kind))
}

/// The functions that the source at `site` calls by convention without
/// writing their names, as [`resolutions`] gives them.
pub fn convention_resolutions<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    inference: &InferenceResult<'db>,
    site: &ConventionSite<'db>,
) -> Vec<DefKind<'db>> {
    use ConventionName as C;
    let delegate = [C::GetValue, C::SetValue, C::ProvideDelegate];
    let called = (site.kind == ConventionSiteKind::Unnamed)
        .then(|| inference.call_resolutions.get(site.expr))
        .flatten();
    inference
        .operator_resolutions_of(site.expr)
        .chain(called)
        .map(|def| crate::symbol::declared_symbol(db, view, &def.kind))
        .filter(|symbol| {
            let name = def_name(db, view.declared(), symbol);
            let convention = name.as_deref().and_then(ConventionName::from_name);
            // One expression can be a delegate and a call of a value.
            match site.kind {
                ConventionSiteKind::Delegate => convention.is_some_and(|c| delegate.contains(&c)),
                ConventionSiteKind::ValueCall => convention == Some(C::Invoke),
                ConventionSiteKind::Unnamed => !convention.is_some_and(|c| delegate.contains(&c)),
            }
        })
        .map(|symbol| crate::navigation::class_property(db, symbol))
        .collect()
}

/// Whether `owner` is declared in Kotlin, source or compiled.
pub(crate) fn declared_in_kotlin(db: &dyn Db, owner: vlie_salsa::TypeId<'_>) -> bool {
    match owner.origin(db) {
        DeclOrigin::Source(file)
        | DeclOrigin::Anonymous { file, .. }
        | DeclOrigin::Local { file, .. } => db
            .lookup_file(file)
            .is_some_and(|s| s.language(db) != vlie_salsa::Language::Java),
        _ => {
            let decl = vlie_def::type_decl(db, owner);
            decl.is_kotlin_file_facade(db) || decl.is_kotlin_class(db)
        }
    }
}

/// The JVM names a Kotlin source declaration projects (ADR-0439): a
/// property's accessors, a function's name, either pinned by `@JvmName` or
/// derived, and the field an object or a companion object is held in, which
/// a Java file resolves to the object (ADR-0679). Empty for anything that
/// isn't a Kotlin source class, function or property.
fn jvm_spellings<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> Vec<JvmName> {
    let owner = match symbol {
        DefKind::Property(member) | DefKind::Function(member) => member.owner,
        DefKind::Type(tid) => *tid,
        _ => return Vec::new(),
    };
    if let DeclOrigin::Bytecode = owner.origin(db)
        && let DefKind::Property(member) = symbol
    {
        let decl = vlie_def::type_decl_in(db, view, owner);
        if let Some(p) = decl
            .kotlin_member(member.index)
            .and_then(|info| info.property())
        {
            let stub = decl
                .class_copy()
                .and_then(|copy| crate::library::class_stub(db, copy.jar_index, &copy.class_path));
            let kind = stub
                .as_ref()
                .and_then(|stub| stub.members.get(member.index as usize))
                .map(|member| &member.kind);
            let (getter, setter, field) = match kind {
                Some(vlie_stubs::MemberKind::Property {
                    getter,
                    setter,
                    backing_field,
                    ..
                }) => (
                    getter.as_deref(),
                    setter.as_deref(),
                    backing_field.as_deref(),
                ),
                _ => (None, None, None),
            };
            return vlie_def::jvm_names::library_property(
                p.jvm.getter.as_ref().map(|s| s.name.as_str()).or(getter),
                p.jvm.setter.as_ref().map(|s| s.name.as_str()).or(setter),
                p.jvm.field.as_ref().map(|s| s.name.as_str()).or(field),
                decl.member(db, member.index)
                    .is_some_and(|m| m.modifiers.contains(vlie_def::Modifiers::STATIC)),
            );
        }
    }
    if declared_in_kotlin(db, owner)
        && let DefKind::Property(member) = symbol
        && let Some(vlie_def::MemberItem::Property(p)) =
            crate::navigation::body_member_item(db, *member)
    {
        return vlie_def::jvm_names::property(&p, vlie_def::jvm_names::Container::Class);
    }
    let DeclOrigin::Source(file) = owner.origin(db) else {
        return Vec::new();
    };
    let Some(source) = db.lookup_file(file) else {
        return Vec::new();
    };
    if !matches!(
        source.language(db),
        vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
    ) {
        return Vec::new();
    }
    let tree = vlie_def::queries::item_tree(db, source);
    let class = vlie_def::class_item_for_fqn(tree, &owner.fqn(db));
    let member = match symbol {
        DefKind::Property(member) | DefKind::Function(member) => *member,
        _ => return class.map(vlie_def::jvm_names::class).unwrap_or_default(),
    };
    match class {
        Some(class) => {
            let container = match class.kind {
                vlie_def::ClassKind::Object => vlie_def::jvm_names::Container::Object,
                vlie_def::ClassKind::CompanionObject => vlie_def::jvm_names::Container::Companion,
                _ => vlie_def::jvm_names::Container::Class,
            };
            match class.members.get(member.index as usize) {
                Some(vlie_def::MemberItem::Property(p)) => {
                    vlie_def::jvm_names::property(p, container)
                }
                Some(vlie_def::MemberItem::Method(f)) => {
                    vlie_def::jvm_names::function(f, container)
                }
                _ => Vec::new(),
            }
        }
        // A member of the file's facade is a top-level declaration.
        None => {
            let top_level = vlie_def::jvm_names::Container::TopLevel;
            match tree.items.get(member.index as usize) {
                Some(vlie_def::Item::Property(p)) => vlie_def::jvm_names::property(p, top_level),
                Some(vlie_def::Item::Function(f)) => vlie_def::jvm_names::function(f, top_level),
                _ => Vec::new(),
            }
        }
    }
}

#[cfg(test)]
mod tests {
    use rowan::{TextRange, TextSize};
    use vlie_salsa::TestDb;

    use super::*;

    fn at(text: &str, needle: &str, nth: usize) -> TextSize {
        TextSize::from(text.match_indices(needle).nth(nth).unwrap().0 as u32)
    }

    /// REQ-9929: definition on the name at `call` leads to the symbol find
    /// references counts there, and highlights mark the names find
    /// references does.
    fn definition_references_and_highlights_agree(
        db: &TestDb,
        file: vlie_salsa::SourceFile,
        text: &str,
        call: &str,
        name: &str,
        expected: fn(&DefKind<'_>) -> bool,
    ) {
        let offset = at(text, call, 0);
        let symbol = crate::symbol_at(db.db(), file, offset).unwrap();
        assert!(expected(&symbol), "{call} names another kind of symbol");
        let name = TextRange::at(offset, TextSize::of(name));
        let references = crate::find_references(db.db(), &symbol, false);
        assert!(
            references.iter().any(|r| r.range == name),
            "find references doesn't count {call}"
        );
        let highlighted = crate::highlights(
            db.db(),
            &crate::document::SyntaxDocument::File(file),
            offset,
        );
        let mut counted: Vec<TextRange> = references
            .iter()
            .filter(|r| r.file == file.file_id(db.db()))
            .map(|r| r.range)
            .chain(
                crate::navigation::def_target(db.db(), &symbol)
                    .filter(|t| t.file == file.file_id(db.db()))
                    .map(|t| t.focus_range),
            )
            .collect();
        counted.sort_by_key(|r| r.start());
        counted.dedup();
        assert_eq!(highlighted, counted);
    }

    #[test]
    fn java_definition_references_and_highlights_agree_on_new() {
        let text = "class Foo { Foo(int x) {} }\nclass U { Object m() { return new Foo(1); } }";
        let mut db = TestDb::new();
        let (file, _) = db.add_java(text);
        db.seal_workspace();
        definition_references_and_highlights_agree(&db, file, text, "Foo(1)", "Foo", |s| {
            matches!(s, DefKind::Constructor(_))
        });
    }

    /// REQ-9929: a Kotlin update names the getter and the setter, so
    /// definition leads to both, and find references and highlights list the
    /// uses of either, a read and a plain write included.
    #[test]
    fn an_update_of_a_java_property_names_both_accessors() {
        let java = "package p;\npublic class J { public int getSize() { return 0; } public void setSize(int s) {} }";
        let kotlin = "package q\nimport p.J\nfun f(j: J) { j.size++; j.size += 1; --j.size; j.size = 2; j.size }";
        let mut db = TestDb::new();
        let (java_file, java_id) = db.add_file_at("src/p/J.java", java, vlie_salsa::Language::Java);
        let (file, _) = db.add_file_at("src/q/F.kt", kotlin, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        let db = db.db();
        let accessors: Vec<DefKind<'_>> = ["getSize", "setSize"]
            .map(|name| crate::symbol_at(db, java_file, at(java, name, 0)).unwrap())
            .into();
        let uses: Vec<TextRange> = (0..5)
            .map(|nth| TextRange::at(at(kotlin, "size", nth), TextSize::of("size")))
            .collect();
        // The names each accessor is used by: the getter's leave out the
        // plain write and the setter's the read.
        let of = [
            (&accessors[0], [&uses[..3], &uses[4..]].concat()),
            (&accessors[1], uses[..4].to_vec()),
        ];
        for (accessor, expected) in &of {
            let found: Vec<TextRange> = crate::find_references(db, accessor, false)
                .iter()
                .map(|r| r.range)
                .collect();
            assert_eq!(found, *expected);
        }
        let document = crate::document::SyntaxDocument::File(file);
        for update in &uses[..3] {
            assert!(crate::symbols_at(db, file, update.start()) == accessors);
            let declared: Vec<TextSize> = crate::definition(db, file, update.start())
                .into_iter()
                .map(|to| match to {
                    crate::Destination::Workspace(t) if t.file == java_id => t.focus_range.start(),
                    to => panic!("{to:?}"),
                })
                .collect();
            assert_eq!(declared, [at(java, "getSize", 0), at(java, "setSize", 0)]);
            assert_eq!(crate::highlights(db, &document, update.start()), uses);
            let mut found = Vec::new();
            let view = crate::navigation::symbol_view(db, file);
            crate::find_references_by_file_in(db, view, &accessors, true, &mut |batch| {
                found.extend(batch.iter().map(|r| r.range));
            });
            assert_eq!(found.len(), uses.len() + 2, "each use once: {found:?}");
        }
        assert!(crate::symbols_at(db, file, uses[3].start()) == accessors[1..]);
        assert!(crate::symbols_at(db, file, uses[4].start()) == accessors[..1]);
    }

    #[test]
    fn kotlin_definition_references_and_highlights_agree_on_a_call() {
        let text =
            "package p\nclass Foo {\n  fun count(x: Int) = x\n  fun m() = count(1) + count(2)\n}";
        let mut db = TestDb::new();
        let (file, _) = db.add_file_at("/w/p/Foo.kt", text, vlie_salsa::Language::Kotlin);
        db.seal_workspace();
        definition_references_and_highlights_agree(&db, file, text, "count(1)", "count", |s| {
            matches!(s, DefKind::Function(_))
        });
    }

    /// REQ-9916: a JVM name renames to the new name's accessor, a pinned
    /// one keeps its text, and a Java getter Kotlin reads as a property
    /// can't become a name that isn't a getter.
    #[test]
    fn spellings_rename_each_way_a_symbol_is_spelled() {
        let kotlin = "package p\nclass Box { var size: Int = 0 }";
        let (db, file) = TestDb::single_kotlin(kotlin);
        let size = crate::symbol_at(db.db(), file, at(kotlin, "size", 0)).unwrap();
        let spellings = Spellings::of(db.db(), &size).unwrap();
        assert_eq!(
            spellings.after("getSize", UseSite::Java, "count"),
            Ok(Some("getCount".into()))
        );
        assert_eq!(
            spellings.after("size", UseSite::KotlinProperty, "count"),
            Ok(Some("count".into()))
        );
        let java = "class J { int getName() { return 0; } boolean isOpen() { return true; } }";
        let (db, file) = TestDb::single_java(java);
        let getter = crate::symbol_at(db.db(), file, at(java, "getName", 0)).unwrap();
        let spellings = Spellings::of(db.db(), &getter).unwrap();
        assert!(spellings.spells("name"));
        assert_eq!(
            spellings.after("name", UseSite::KotlinProperty, "getTitle"),
            Ok(Some("title".into()))
        );
        assert_eq!(
            spellings.after("`name`", UseSite::KotlinProperty, "getTitle"),
            Ok(Some("title".into()))
        );
        assert!(spellings.names_property("`name`"));
        for not_a_getter in ["title", "setTitle"] {
            assert!(
                spellings
                    .after("name", UseSite::KotlinProperty, not_a_getter)
                    .is_err(),
                "{not_a_getter}"
            );
        }
        // A setter is written as the property of either getter it pairs with.
        let java = "class J { void setOpen(boolean b) {} }";
        let (db, file) = TestDb::single_java(java);
        let setter = crate::symbol_at(db.db(), file, at(java, "setOpen", 0)).unwrap();
        let spellings = Spellings::of(db.db(), &setter).unwrap();
        for (spelled, renamed) in [("open", "shut"), ("isOpen", "isShut")] {
            assert_eq!(
                spellings.after(spelled, UseSite::KotlinProperty, "setShut"),
                Ok(Some(renamed.into()))
            );
            for not_a_setter in ["shut", "getShut"] {
                assert!(
                    spellings
                        .after(spelled, UseSite::KotlinProperty, not_a_setter)
                        .is_err(),
                    "{not_a_setter}"
                );
            }
        }
        let java = "class J { int getName() { return 0; } boolean isOpen() { return true; } }";
        let (db, file) = TestDb::single_java(java);
        let is_getter = crate::symbol_at(db.db(), file, at(java, "isOpen", 0)).unwrap();
        let spellings = Spellings::of(db.db(), &is_getter).unwrap();
        assert!(
            spellings
                .after("isOpen", UseSite::KotlinProperty, "fetch")
                .is_err()
        );
        assert_eq!(
            spellings.after("isOpen", UseSite::Kotlin, "fetch"),
            Ok(Some("fetch".into()))
        );
    }

    /// A Kotlin name is a property read unless it's a call's callee or a
    /// callable reference.
    #[test]
    fn a_kotlin_use_site_tells_a_read_from_a_call() {
        let text = "package p\nfun f(j: J) { j.isOpen; j.isOpen(); j?.isOpen; isOpen; j::isOpen }";
        use vlie_parser::AstNode;
        let parse = vlie_parser::parse_kotlin(text, vlie_parser::ParseMode::Full);
        let root = parse.tree().syntax().clone();
        let sites: Vec<UseSite> = root
            .descendants_with_tokens()
            .filter_map(|e| e.into_token())
            .filter(|t| t.text() == "isOpen")
            .map(|t| UseSite::of(&t, vlie_salsa::Language::Kotlin))
            .collect();
        assert_eq!(
            sites,
            [
                UseSite::KotlinProperty,
                UseSite::Kotlin,
                UseSite::KotlinProperty,
                UseSite::KotlinProperty,
                UseSite::Kotlin,
            ]
        );
    }
}
