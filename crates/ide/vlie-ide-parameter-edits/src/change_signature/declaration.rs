// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The function whose signature changes, and whether anything but its calls
//! depends on its parameters.

use rowan::TextRange;
use vlie_core::Language;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_item_tree::{FunctionItem, MemberItem, Modifiers, Visibility};
use vlie_parse_queries::{SyntaxNode, SyntaxToken};
use vlie_salsa::{DeclOrigin, SourceFile, VlieDatabase};
use vlie_syntax_kind::SyntaxKind;

use super::Refusal;
use super::effects::tokens;
use crate::navigation::{
    declaration_node, declaration_node_at, def_location, header_name, names, symbol_at, type_decl,
};
use crate::references::ReferenceKind;
use crate::symbol::SymbolId;

/// A Java method or a Kotlin function of a workspace file.
pub struct Declaration<'db> {
    pub db: &'db VlieDatabase,
    pub file: SourceFile,
    pub view: vlie_declaration_index::ClassViewKey<'db>,
    pub member: MemberId<'db>,
    pub item: FunctionItem,
    pub node: SyntaxNode,
    /// The parameter list.
    pub list: SyntaxNode,
    /// The value parameters, a Java receiver parameter left out.
    pub parameters: Vec<SyntaxNode>,
}

impl<'db> Declaration<'db> {
    /// The function whose parameter `range` stands in, and the parameter's
    /// index.
    pub fn at(db: &'db VlieDatabase, file: SourceFile, range: TextRange) -> Option<(Self, usize)> {
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let (parameter, node) =
            vlie_parse_queries::positioning::token_at_offset(&root, range.start())
                .filter_map(|token| {
                    token.parent_ancestors().find_map(|parameter| {
                        let node = function_of(&parameter)?;
                        vlie_parse_queries::positioning::significant_range(
                            &root,
                            parameter.text_range(),
                        )
                        .contains_range(range)
                        .then_some((parameter, node))
                    })
                })
                .next()?;
        let name = header_name(&node)?;
        let DefKind::Function(member) = symbol_at(db, file, name.text_range().start())? else {
            return None;
        };
        let declaration = Self::new(db, file, member, node)?;
        let index = declaration
            .parameters
            .iter()
            .position(|p| *p == parameter)?;
        Some((declaration, index))
    }

    /// The function `id` names, when `file` still declares it.
    pub fn named(db: &'db VlieDatabase, file: SourceFile, id: &SymbolId) -> Option<Self> {
        let symbol = id.resolve(db)?;
        let DefKind::Function(member) = symbol else {
            return None;
        };
        let location = def_location(db, &symbol)?;
        if !vlie_salsa::same_declaring_file(db, location.file, file.file_id(db)) {
            return None;
        }
        // That tree leaves expression bodies out, and the full one doesn't.
        let node = declaration_node(db, location.file, location.ast_id)?;
        let root = vlie_parse_queries::queries::full_cst(db, file).cst();
        let node = declaration_node_at(&root, (node.text_range(), node.kind()))?;
        Self::new(db, file, member, node)
    }

    fn new(
        db: &'db VlieDatabase,
        file: SourceFile,
        member: MemberId<'db>,
        node: SyntaxNode,
    ) -> Option<Self> {
        let item = function_item(db, member)?;
        let list = node
            .children()
            .find(|c| matches!(c.kind(), SyntaxKind::PARAM_LIST | SyntaxKind::KT_PARAM_LIST))?;
        let parameters: Vec<_> = list
            .children()
            .filter(|p| function_of(p).is_some())
            .collect();
        // A recovered list can hold a parameter the item leaves out.
        (parameters.len() == item.params.len()).then_some(Self {
            db,
            file,
            view: crate::navigation::symbol_view(db, file),
            member,
            item,
            node,
            list,
            parameters,
        })
    }

    pub fn symbol(&self) -> DefKind<'db> {
        DefKind::Function(self.member)
    }

    pub fn is_kotlin(&self) -> bool {
        self.file.language(self.db).is_kotlin()
    }

    /// The name of the parameter at `index`, as the declaration writes it.
    pub fn name(&self, index: usize) -> Option<SyntaxToken> {
        header_name(&self.parameters[index])
    }

    pub fn is_vararg(&self, index: usize) -> bool {
        self.item.params[index]
            .modifiers
            .contains(Modifiers::VARARG)
    }

    pub fn has_default(&self, index: usize) -> bool {
        self.item.params[index].has_default()
    }

    pub fn jvm_overloads(&self) -> bool {
        self.is_kotlin() && self.annotated("JvmOverloads")
    }

    /// The Java value parameter indices after omitting the rightmost defaults.
    pub fn java_parameters(&self, count: usize) -> Option<Vec<usize>> {
        let mut kept: Vec<_> = (0..self.parameters.len()).collect();
        if count < kept.len() && !self.jvm_overloads() {
            return None;
        }
        while count < kept.len() {
            let position = kept.iter().rposition(|&index| self.has_default(index))?;
            kept.remove(position);
        }
        Some(kept)
    }

    /// A default can only read a parameter that precedes it.
    pub fn check_default_order(&self, left: usize) -> Result<(), Refusal> {
        let (Some(value), Some(name)) = (self.default_value(left + 1), self.name(left)) else {
            return Ok(());
        };
        let parameter = symbol_at(self.db, self.file, name.text_range().start());
        let spelled = vlie_parse_queries::identifier_name(name.text());
        let depends = value
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|token| match token.kind() {
                SyntaxKind::STRING_REF => {
                    vlie_parse_queries::kotlin_string_ref_name(token.text()) == spelled
                }
                SyntaxKind::IDENT => names(token, spelled) && !is_argument_label(token),
                _ => false,
            })
            .any(|token| {
                symbol_at(self.db, self.file, token.text_range().start())
                    .is_none_or(|symbol| Some(symbol) == parameter)
            });
        if depends {
            return Err(Refusal::DefaultDependency);
        }
        Ok(())
    }

    pub fn default_value(&self, index: usize) -> Option<SyntaxNode> {
        vlie_item_tree::decl_syntax::default_value_node(
            &self.parameters[index],
            self.file.language(self.db),
        )
    }

    pub fn default_effects(&self, index: usize) -> super::effects::Effects {
        let Some(value) = self.default_value(index) else {
            return super::effects::Effects::NONE;
        };
        let Some(root) = self.node.ancestors().last() else {
            return super::effects::Effects::RUN;
        };
        super::effects::Evaluation {
            db: self.db,
            file: self.file,
            root: &root,
        }
        .of(&value)
    }

    /// Whether a new parameter name can capture a reference in the body
    /// or in a default of a parameter following the insertion point.
    pub fn may_shadow(&self, index: usize, name: &str) -> bool {
        let start = self
            .parameters
            .get(index)
            .map_or(self.list.text_range().end(), |parameter| {
                parameter.text_range().start()
            });
        tokens(&self.node)
            .filter(|token| token.text_range().start() >= start)
            .any(|token| may_read(&token, name))
    }

    /// Whether passing null to the parameter at `index` throws at the call:
    /// its type is a JVM primitive, as Java's `int` and Kotlin's `Int` are.
    pub fn takes_primitive(&self, index: usize) -> bool {
        !self.is_vararg(index)
            && crate::moniker::parameter_erasure(
                self.db,
                self.member.owner,
                self.member.index,
                &self.item.params[index].type_ref,
            )
            // Any other descriptor is a class or an array.
            .is_some_and(|descriptor| descriptor.len() == 1)
    }

    /// Where the parameter at `index` stands among the items of the
    /// parameter list, which a Java receiver parameter can start.
    pub fn position(&self, index: usize) -> usize {
        let receivers = self
            .list
            .children()
            .filter(|c| c.kind() == SyntaxKind::PARAM && function_of(c).is_none())
            .count();
        index + receivers
    }

    /// Whether something besides the calls of the function fixes its
    /// parameters. It reads declarations only, so an editor can ask at each
    /// cursor move.
    ///
    /// # Errors
    ///
    /// What fixes them.
    pub fn is_free(&self) -> Result<(), Refusal> {
        let db = self.db;
        let modifiers = self.item.modifiers;
        let errors = &vlie_parse_queries::queries::full_cst(db, self.file).errors;
        if errors
            .iter()
            .any(|error| error.range.intersect(self.node.text_range()).is_some())
        {
            return Err(Refusal::SyntaxError);
        }
        if vlie_salsa::is_generated(db, self.file)
            || crate::rename::plugin_declaration(db, self.file, &self.symbol())
        {
            return Err(Refusal::Generated);
        }
        if self.is_called_by_name() {
            return Err(Refusal::EntryPoint);
        }
        if modifiers.contains(Modifiers::NATIVE | Modifiers::EXTERNAL) {
            return Err(Refusal::Native);
        }
        let class = type_decl(db, self.view, self.member.owner);
        if (modifiers | class.modifiers(db)).contains(Modifiers::EXPECT | Modifiers::ACTUAL) {
            return Err(Refusal::ExpectActual);
        }
        if modifiers.contains(Modifiers::OPERATOR | Modifiers::INFIX) {
            return Err(Refusal::Convention);
        }
        if !self.item.context_params.is_empty() {
            return Err(Refusal::ContextParameter);
        }
        self.overrides_nothing()
    }

    /// Whether a launcher or the Java runtime calls the function by its name
    /// and its parameters: a program's `main`, or the hooks of Java
    /// serialization.
    fn is_called_by_name(&self) -> bool {
        match self.item.name.as_str() {
            "main" => true,
            "readObject" | "writeObject" => {
                self.item.visibility == Visibility::Private && self.item.params.len() == 1
            }
            _ => false,
        }
    }

    /// Whether `name` is a component of the record that declares the method.
    pub fn is_record_component(&self, name: &str) -> bool {
        let DeclOrigin::Source(file) = self.member.owner.origin(self.db) else {
            return false;
        };
        self.db.lookup_file(file).is_some_and(|source| {
            let tree = vlie_item_tree::queries::item_tree(self.db, source);
            vlie_declaration_index::class_item_for_fqn(tree, &self.member.owner.fqn(self.db))
                .is_some_and(|class| {
                    class
                        .record_components
                        .iter()
                        .any(|component| component.name.as_str() == name)
                })
        })
    }

    fn annotated(&self, name: &str) -> bool {
        self.item
            .annotations
            .iter()
            .any(|annotation| annotation.simple_name_is(name))
    }

    /// Whether no other declaration, a lambda included, has to keep the same
    /// parameters.
    fn overrides_nothing(&self) -> Result<(), Refusal> {
        let (db, view) = (self.db, self.view);
        let modifiers = self.item.modifiers;
        if modifiers.contains(Modifiers::OVERRIDE) || self.annotated("Override") {
            return Err(Refusal::Overrides);
        }
        let class = type_decl(db, view, self.member.owner);
        if modifiers.contains(Modifiers::STATIC)
            || self.item.visibility == Visibility::Private
            || class.is_kotlin_file_facade(db)
        {
            return Ok(());
        }
        if !vlie_inference_bodies::supertypes_resolved(db, view, self.member.owner) {
            return Err(Refusal::UnknownSupertype);
        }
        if crate::references::override_family(db, &self.symbol()).len() > 1
            || crate::implementation::implements_through_subtype(db, view, self.member)
        {
            return Err(Refusal::Overrides);
        }
        if !self.item.has_body
            && crate::implementation::has_functional_interface(db, view, self.member.owner)
        {
            return Err(Refusal::Lambda);
        }
        Ok(())
    }

    /// Whether nothing reads, writes or may name the parameter at `index`.
    ///
    /// # Errors
    ///
    /// Why the parameter has to stay.
    pub fn is_unused(&self, index: usize) -> Result<(), Refusal> {
        let (db, file) = (self.db, self.file);
        if !self.item.has_body {
            return Err(Refusal::NoBody);
        }
        let name = self.name(index).ok_or(Refusal::SyntaxError)?;
        let parameter = symbol_at(db, file, name.text_range().start())
            .filter(|symbol| matches!(symbol, DefKind::Local { .. }))
            .ok_or(Refusal::Used)?;
        // The label of a named argument goes with its argument.
        let root = self.node.ancestors().last().ok_or(Refusal::SyntaxError)?;
        if crate::file_references(db, file)
            .of(&parameter)
            .iter()
            .filter(|(_, kind)| *kind != ReferenceKind::Declaration)
            .any(|(range, _)| {
                root.covering_element(*range)
                    .into_token()
                    .is_none_or(|token| !is_argument_label(&token))
            })
        {
            return Err(Refusal::Used);
        }
        // A name that resolves to nothing can still mean the parameter.
        let spelled = vlie_parse_queries::identifier_name(name.text());
        let named = self
            .node
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .filter(|token| token.kind() == SyntaxKind::IDENT && *token != name)
            .filter(|token| names(token, spelled) && !is_argument_label(token))
            .any(|token| {
                symbol_at(db, file, token.text_range().start())
                    .is_none_or(|symbol| symbol == parameter)
            });
        if named {
            return Err(Refusal::Used);
        }
        // An argument for a type parameter decides the type argument.
        let types_name = |token: &SyntaxToken| {
            self.item
                .type_params
                .iter()
                .any(|p| names(token, p.name.as_str()))
        };
        if self.parameters[index]
            .descendants_with_tokens()
            .filter_map(rowan::NodeOrToken::into_token)
            .any(|token| token.kind() == SyntaxKind::IDENT && token != name && types_name(&token))
        {
            return Err(Refusal::TypeArgument);
        }
        Ok(())
    }
}

/// The method or function whose value parameter `parameter` is.
fn function_of(parameter: &SyntaxNode) -> Option<SyntaxNode> {
    if !matches!(parameter.kind(), SyntaxKind::PARAM | SyntaxKind::KT_PARAM) {
        return None;
    }
    if vlie_item_tree::decl_syntax::is_receiver_parameter(parameter) {
        return None;
    }
    let function = parameter.parent()?.parent()?;
    matches!(
        function.kind(),
        SyntaxKind::METHOD_DECL | SyntaxKind::KT_FUN_DECL
    )
    .then_some(function)
}

/// Whether `token` is the label of a Kotlin named argument, which names a
/// parameter of the function called there.
fn is_argument_label(token: &SyntaxToken) -> bool {
    token.parent().is_some_and(|name| {
        name.kind() == SyntaxKind::KT_NAME_REF
            && name
                .parent()
                .is_some_and(|argument| argument.kind() == SyntaxKind::KT_VALUE_ARG)
    })
}

/// Whether the Kotlin `token` can name a parameter `name` in its scope.
pub fn may_read(token: &SyntaxToken, name: &str) -> bool {
    if token.kind() == SyntaxKind::STRING_REF {
        return vlie_parse_queries::kotlin_string_ref_name(token.text()) == name;
    }
    if token.kind() != SyntaxKind::IDENT || !names(token, name) || is_argument_label(token) {
        return false;
    }
    let Some(reference) = token.parent().filter(|node| {
        matches!(
            node.kind(),
            SyntaxKind::KT_NAME_REF | SyntaxKind::KT_NAME_EXPR
        )
    }) else {
        return false;
    };
    let expression = reference
        .parent()
        .filter(|node| node.kind() == SyntaxKind::KT_NAME_EXPR)
        .unwrap_or(reference);
    // A qualified selector still names the member of its receiver.
    !expression.parent().is_some_and(|parent| {
        matches!(
            parent.kind(),
            SyntaxKind::KT_DOT_EXPR | SyntaxKind::KT_SAFE_ACCESS_EXPR
        ) && parent.last_child().as_ref() == Some(&expression)
    })
}

/// The item of `member`, a member of a source class or of a Kotlin file's
/// facade.
fn function_item(db: &VlieDatabase, member: MemberId<'_>) -> Option<FunctionItem> {
    let DeclOrigin::Source(file) = member.owner.origin(db) else {
        return None;
    };
    let tree = vlie_item_tree::queries::item_tree(db, db.lookup_file(file)?);
    let index = member.index as usize;
    match vlie_declaration_index::class_item_for_fqn(tree, &member.owner.fqn(db)) {
        Some(class) => match class.members.get(index)? {
            MemberItem::Method(function) => Some(function.clone()),
            _ => None,
        },
        None => match tree.items.get(index)? {
            vlie_item_tree::Item::Function(function) => Some(function.clone()),
            _ => None,
        },
    }
}

/// The languages the rewrites serve. A script declares functions as a
/// Kotlin file does.
pub const LANGUAGES: &[Language] = &[Language::Java, Language::Kotlin, Language::KotlinScript];
