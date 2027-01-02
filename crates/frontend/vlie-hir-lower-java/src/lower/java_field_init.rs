// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! File-scoped Java field initialization lowering.

use rustc_hash::FxHashSet;
use smol_str::SmolStr;
use vlie_core::Language;
use vlie_item_tree::queries::item_tree;
use vlie_item_tree::{DeclarationNodeTable, Item, MemberItem};
use vlie_parse_queries::SyntaxNode;
use vlie_parse_queries::queries::full_cst;
use vlie_syntax_kind::SyntaxKind;

use crate::{BodyWithSourceMap, FunctionLoc};

use super::ctx::LoweringCtx;
use super::lower_java;

/// A Java class's field-initialization body (JLS 16.9) and the facts its
/// checks read. See `lower_java::field_init`.
pub struct FieldInitBody<'db> {
    pub body: BodyWithSourceMap<'db>,
    /// Each blank `final` field the body tracks, with the range of its name.
    pub fields: Box<[(crate::BindingId<'db>, rowan::TextRange)]>,
    /// Whether the constructor invokes `this(...)`, after any prologue, so
    /// that another constructor initializes the fields.
    pub delegates: bool,
    /// Whether the constructor is a record's compact one, which assigns each
    /// component's field its body leaves unassigned (JLS 8.10.4.2).
    pub compact: bool,
    /// The closing brace of the constructor's body.
    pub end: Option<rowan::TextRange>,
    /// The constructor's early construction context (JLS 8.8.7.1): its body
    /// from the opening brace to the end of its explicit invocation, where
    /// reading a field is an error whatever it holds.
    pub early: Option<rowan::TextRange>,
    /// The ranges of the initializer blocks the body runs.
    pub initializers: Box<[rowan::TextRange]>,
}

/// Lowers the field initializations of one Java file using its declaration table.
/// Keep this context in the consuming query so its syntax handles remain local.
pub struct JavaFieldInitLowering<'db> {
    db: &'db dyn vlie_salsa::Db,
    file: vlie_salsa::SourceFile,
    tree: &'db vlie_item_tree::ItemTree,
    declarations: DeclarationNodeTable,
}

impl<'db> JavaFieldInitLowering<'db> {
    /// The declaration tree this lowering context reads.
    pub fn tree(&self) -> &'db vlie_item_tree::ItemTree {
        self.tree
    }

    /// Indexes the current CST once, or returns `None` for a non-Java file.
    pub fn new(db: &'db dyn vlie_salsa::Db, file: vlie_salsa::SourceFile) -> Option<Self> {
        if file.language(db) != Language::Java {
            return None;
        }
        let root = full_cst(db, file).cst();
        Some(Self {
            db,
            file,
            tree: item_tree(db, file),
            declarations: DeclarationNodeTable::new(&root, Language::Java),
        })
    }

    /// Lowers the initialization `kind` of a class declared in this file.
    /// Returns `None` when the class or constructor cannot be found, or the
    /// class has no blank `final` field of that kind.
    pub fn lower(
        &self,
        class: FunctionLoc<'db>,
        kind: lower_java::FieldInit,
    ) -> Option<FieldInitBody<'db>> {
        let db = self.db;
        let source_file = self.file;
        if class.file(db) != source_file.file_id(db) {
            return None;
        }
        let item_loc = class.item_loc(db)?;
        let class_item = vlie_declaration_index::navigate_class_item(self.tree, item_loc);
        let extensions =
            vlie_extension_declarations::extensions::java_declarations(db, source_file);
        let extended_class =
            vlie_declaration_index::navigate_class_item(&extensions.tree, item_loc)?;
        let declarations = &self.declarations;
        let class_body = class_item
            .and_then(|item| declarations.get(item.ast_id))
            .and_then(|node| {
                node.children()
                    .find(|c| matches!(c.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY))
            });
        if class_item.is_some() && class_body.is_none() {
            return None;
        }
        let ctor = match kind {
            lower_java::FieldInit::Constructor(index) => {
                match class_item?.members.get(index as usize)? {
                    MemberItem::Constructor(c) => Some(declarations.get(c.ast_id)?),
                    _ => return None,
                }
            }
            _ => None,
        };
        let plugin = match kind {
            lower_java::FieldInit::PluginConstructor(index) => {
                let added = extensions.synthetic(item_loc, index)?;
                let init = added.constructor_init.as_ref()?;
                let cause = declarations.get(added.cause)?;
                let site = match init.origin {
                    Some(origin) => annotations_of(cause).nth(origin as usize)?,
                    None => cause.clone(),
                };
                Some(lower_java::PluginConstructorBody {
                    assigns: &init.assigns,
                    site,
                })
            }
            _ => None,
        };
        // The fields a plugin makes final (`@Value`, `@FieldDefaults`), and the
        // fields whose type a plugin rewrote (`@Getter(lazy = true)`, which moves
        // the field's written initializer out of the constructor into the lazy
        // getter method).
        let made_final: FxHashSet<SmolStr> = extended_class
            .members
            .iter()
            .filter_map(|m| match m {
                MemberItem::Field(f) if f.modifiers.contains(vlie_item_tree::Modifiers::FINAL) => {
                    Some(SmolStr::new(f.name.as_str()))
                }
                _ => None,
            })
            .collect();
        let skipped_initializers: FxHashSet<SmolStr> = extensions
            .facts_of(item_loc)
            .filter_map(|fact| match fact {
                vlie_extension_declarations::extensions::ClassFact::RetypedField { field_slot } => {
                    match class_item?.members.get(*field_slot as usize) {
                        Some(MemberItem::Field(field)) => Some(SmolStr::new(field.name.as_str())),
                        _ => None,
                    }
                }
                _ => None,
            })
            .collect();

        // A generated class has no Java initializer syntax. Its
        // constructor's explicit assignment contract is the initialization
        // sequence described by the extension ABI.
        let synthetic_fields: Vec<_> = if class_item.is_none() && plugin.is_some() {
            extended_class
                .members
                .iter()
                .enumerate()
                .filter_map(|(index, member)| {
                    let MemberItem::Field(field) = member else {
                        return None;
                    };
                    if !field.modifiers.contains(vlie_item_tree::Modifiers::FINAL)
                        || field.modifiers.contains(vlie_item_tree::Modifiers::STATIC)
                        || field.has_initializer
                    {
                        return None;
                    }
                    let synthetic = extensions.synthetic(item_loc, index as u32)?;
                    let site = declarations.get(synthetic.cause)?;
                    Some((SmolStr::new(field.name.as_str()), site.clone()))
                })
                .collect()
        } else {
            Vec::new()
        };
        let overrides = lower_java::FieldInitOverrides {
            made_final: &made_final,
            skipped_initializers: &skipped_initializers,
            synthetic_fields: &synthetic_fields,
        };
        lower_field_init_body(
            db,
            class,
            class_body.as_ref(),
            kind,
            ctor,
            plugin.as_ref(),
            &overrides,
        )
    }

    /// Lowers the field initializations of every local and anonymous class
    /// of this file, at any depth, with the top-level class scope and kind
    /// of initialization. A kind with no blank `final` field has no entry.
    pub fn local_class_inits(
        &self,
    ) -> Vec<(FunctionLoc<'db>, lower_java::FieldInit, FieldInitBody<'db>)> {
        let db = self.db;
        let file = self.file;
        let tree = self.tree;
        let declarations = &self.declarations;
        // No plugin extends a local or anonymous class.
        let no_plugin = FxHashSet::default();
        let mut out = Vec::new();
        for (index, item) in tree.items.iter().enumerate() {
            let Item::Class(class_item) = item else {
                continue;
            };
            let Some(class_node) = declarations.get(class_item.ast_id) else {
                continue;
            };
            let scope = FunctionLoc::of_member(
                db,
                file.file_id(db),
                vlie_declaration_types::ItemLoc::top_level(index as u32),
                0,
            );
            for body in class_node.descendants().filter(|n| {
                matches!(n.kind(), SyntaxKind::CLASS_BODY | SyntaxKind::ENUM_BODY)
                    && n.ancestors()
                        .skip(1)
                        .take_while(|a| a != class_node)
                        .any(|a| {
                            matches!(
                                a.kind(),
                                SyntaxKind::NEW_EXPR
                                    | SyntaxKind::ENUM_CONSTANT
                                    | SyntaxKind::BLOCK
                                    | SyntaxKind::SWITCH_CASE
                                    | SyntaxKind::SWITCH_RULE
                            )
                        })
            }) {
                let ctors: Vec<SyntaxNode> = body
                    .children()
                    .filter(|c| c.kind() == SyntaxKind::CONSTRUCTOR_DECL)
                    .collect();
                let mut kinds = vec![(lower_java::FieldInit::Static, None)];
                if ctors.is_empty() {
                    kinds.push((lower_java::FieldInit::DefaultConstructor, None));
                } else {
                    kinds.extend(
                        ctors
                            .into_iter()
                            .enumerate()
                            .map(|(i, c)| (lower_java::FieldInit::Constructor(i as u32), Some(c))),
                    );
                }
                let no_overrides = lower_java::FieldInitOverrides {
                    made_final: &no_plugin,
                    skipped_initializers: &no_plugin,
                    synthetic_fields: &[],
                };
                for (kind, ctor) in kinds {
                    if let Some(init) = lower_field_init_body(
                        db,
                        scope,
                        Some(&body),
                        kind,
                        ctor.as_ref(),
                        None,
                        &no_overrides,
                    ) {
                        out.push((scope, kind, init));
                    }
                }
            }
        }
        out
    }
}

/// The annotations of the declaration `node`, in source order.
fn annotations_of(node: &SyntaxNode) -> impl Iterator<Item = SyntaxNode> {
    node.children()
        .filter(|c| c.kind() == SyntaxKind::MODIFIER_LIST)
        .flat_map(|m| m.children())
        .filter(|c| c.kind() == SyntaxKind::ANNOTATION)
}

/// Lower the field initialization `kind` of the class body `class_body` in
/// `scope`, `ctor` being the constructor for [`lower_java::FieldInit::Constructor`].
fn lower_field_init_body<'db>(
    db: &'db dyn vlie_salsa::Db,
    scope: FunctionLoc<'db>,
    class_body: Option<&SyntaxNode>,
    kind: lower_java::FieldInit,
    ctor: Option<&SyntaxNode>,
    plugin: Option<&lower_java::PluginConstructorBody<'_>>,
    overrides: &lower_java::FieldInitOverrides<'_>,
) -> Option<FieldInitBody<'db>> {
    let mut ctx = LoweringCtx::new(db, scope);
    let lowered = lower_java::lower_field_init(&mut ctx, class_body, kind, ctor, plugin, overrides);
    let body_expr = lowered.body?;
    Some(FieldInitBody {
        body: ctx.finish(Box::new([]), Some(body_expr)),
        fields: lowered.fields.into_boxed_slice(),
        delegates: lowered.delegates,
        compact: lowered.compact,
        end: lowered.end,
        early: lowered.early,
        initializers: lowered.initializers.into_boxed_slice(),
    })
}
