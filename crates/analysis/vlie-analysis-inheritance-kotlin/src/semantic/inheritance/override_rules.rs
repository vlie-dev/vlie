// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The rules of what a class declares against what it inherits, read from the
//! override table.

use super::*;
use vlie_core::TargetPlatform;

// ── K13003–K13010 the override table ─────────────────────────────────────────

/// K13003–K13010: the override rules of a class or object, each read from its
/// override table (SPC-1640).
///
/// - **K13003** an `override` member has the signature of no inherited one;
/// - **K13004** it overrides a `final` member;
/// - **K13005** a concrete class leaves an inherited abstract member without
///   an implementation;
/// - **K13006** a class inherits two implementations of one signature, or an
///   implementation beside an abstract member of another interface;
/// - **K13007** an override's return type doesn't conform;
/// - **K13008** an override property's type doesn't conform;
/// - **K13009** a `val` overrides a `var`;
/// - **K13010** an override disagrees on `suspend`.
///
/// A rule that claims a member is absent (K13003–K13006) stays silent when the
/// table is incomplete or a signature is uncertain.
pub struct KotlinOverrideRulesCheck;

impl SemanticCheck for KotlinOverrideRulesCheck {
    fn name(&self) -> &'static str {
        "KotlinOverrideRulesCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[
            DiagnosticKind::KNothingToOverride,
            DiagnosticKind::KOverridingFinalMember,
            DiagnosticKind::KAbstractMemberNotImplemented,
            DiagnosticKind::KInheritedMemberConflict,
            DiagnosticKind::KOverrideReturnTypeMismatch,
            DiagnosticKind::KOverridePropertyTypeMismatch,
            DiagnosticKind::KVarOverriddenByVal,
            DiagnosticKind::KSuspendOverrideMismatch,
        ]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOverrideRulesVisitor { declarations: None })
    }
}

struct KotlinOverrideRulesVisitor {
    /// The file's declaration nodes, indexed on the first override to report.
    declarations: Option<DeclarationNodeTable>,
}

impl SemanticVisitor for KotlinOverrideRulesVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_CLASS_DECL, SyntaxKind::KT_OBJECT_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        let Some(tid) = declared_class(cx, node) else {
            return;
        };
        let Some(item) = class_item_of(cx, tid) else {
            return;
        };
        let overrides = item.members.iter().any(|m| match m {
            MemberItem::Method(f) => f.modifiers.contains(Modifiers::OVERRIDE),
            MemberItem::Property(p) => p.modifiers.contains(Modifiers::OVERRIDE),
            _ => false,
        });
        if !overrides && item.superclass.is_none() && item.interfaces.is_empty() {
            return;
        }
        let table = vlie_inference_bodies::override_table(cx.db(), cx.view(), tid);
        self.check_overrides(node, tid, item, &table, cx, out);
        check_inherited(node, tid, item, &table, cx, out);
    }
}

impl KotlinOverrideRulesVisitor {
    /// The rules of each `override` member.
    fn check_overrides(
        &mut self,
        node: &SyntaxNode,
        tid: TypeId<'_>,
        item: &ClassItem,
        table: &OverrideTable<'_>,
        cx: &SemanticContext<'_>,
        out: &mut Vec<Diagnostic>,
    ) {
        let mut comparer = Comparer::new(cx.db(), cx.view(), tid);
        for (member, overrides) in table.declared.iter().zip(&table.overrides) {
            if !member.is_override {
                continue;
            }
            let ast_id = match item.members.get(member.index as usize) {
                Some(MemberItem::Method(f)) => f.ast_id,
                Some(MemberItem::Property(p)) => p.ast_id,
                _ => continue,
            };
            let declarations = self.declarations.get_or_insert_with(|| {
                let root = node.ancestors().last().unwrap_or_else(|| node.clone());
                DeclarationNodeTable::new(&root, Language::Kotlin)
            });
            let Some(range) = declarations
                .get(ast_id)
                .and_then(|n| n.children().find(|c| c.kind() == SyntaxKind::KT_NAME))
                .map(|n| n.text_range())
            else {
                continue;
            };
            let name = SmolStr::new(member.name.as_str());
            let mut report = |kind, args: Vec<SmolStr>| {
                out.push(Diagnostic::with_args(kind, range, args));
            };
            let certain = table.complete && !overrides.uncertain;
            let above = || overrides.overridden.iter().map(|&m| &table.inherited[m]);
            if overrides.overridden.is_empty() {
                if certain {
                    report(DiagnosticKind::KNothingToOverride, vec![name]);
                }
                continue;
            }
            if certain && let Some(sup) = above().find(|sup| sup.is_final) {
                report(
                    DiagnosticKind::KOverridingFinalMember,
                    vec![name.clone(), sup.owner_name(cx.db())],
                );
            }
            if member.property {
                let conforms = above().all(|sup| {
                    if member.is_var && sup.is_var {
                        comparer.same_type(member, sup)
                    } else {
                        comparer.conforms(member, sup)
                    }
                });
                if !conforms {
                    report(
                        DiagnosticKind::KOverridePropertyTypeMismatch,
                        vec![name.clone()],
                    );
                }
                if !member.is_var && above().any(|sup| sup.is_var) {
                    report(DiagnosticKind::KVarOverriddenByVal, vec![name]);
                }
            } else {
                if !above().all(|sup| comparer.conforms(member, sup)) {
                    report(
                        DiagnosticKind::KOverrideReturnTypeMismatch,
                        vec![name.clone()],
                    );
                }
                if above().any(|sup| sup.suspend != member.suspend) {
                    report(DiagnosticKind::KSuspendOverrideMismatch, vec![name]);
                }
            }
        }
    }
}

// ── K13011 default values in an override ─────────────────────────────────────

/// K13011: an `override` function restates a parameter default.
///
/// A member of a named class or object that overrides nothing is left to
/// K13003, or to the unresolved supertype, as kotlinc does. An object literal
/// or enum entry has no override table, so its `override` is taken as written.
pub struct KotlinOverrideDefaultValueCheck;

impl SemanticCheck for KotlinOverrideDefaultValueCheck {
    fn name(&self) -> &'static str {
        "KotlinOverrideDefaultValueCheck"
    }

    fn codes(&self) -> &'static [DiagnosticKind] {
        &[DiagnosticKind::KDefaultValueInOverride]
    }

    fn visitor(&self) -> Box<dyn SemanticVisitor> {
        Box::new(KotlinOverrideDefaultValueVisitor { declarations: None })
    }
}

struct KotlinOverrideDefaultValueVisitor {
    declarations: Option<DeclarationNodeTable>,
}

impl SemanticVisitor for KotlinOverrideDefaultValueVisitor {
    fn interested_kinds(&self) -> &'static [SyntaxKind] {
        &[SyntaxKind::KT_FUN_DECL]
    }

    fn visit(&mut self, node: &SyntaxNode, cx: &SemanticContext<'_>, out: &mut Vec<Diagnostic>) {
        if !has_modifier(node, "override") {
            return;
        }
        let Some(body) = node
            .parent()
            .filter(|p| p.kind() == SyntaxKind::KT_CLASS_BODY)
        else {
            return;
        };
        let mut defaults = node
            .children()
            .filter(|c| c.kind() == SyntaxKind::KT_PARAM_LIST)
            .flat_map(|list| list.children())
            .filter(|param| {
                param.kind() == SyntaxKind::KT_PARAM
                    && param
                        .children_with_tokens()
                        .any(|e| e.kind() == SyntaxKind::EQ)
            })
            .peekable();
        if defaults.peek().is_none() || overrides_nothing(node, &body, cx, &mut self.declarations) {
            return;
        }
        out.extend(defaults.map(|param| {
            Diagnostic::new(DiagnosticKind::KDefaultValueInOverride, param.text_range())
        }));
    }
}

/// Whether the override table of the class or object holding `body` shows that
/// the function `node` overrides no member.
fn overrides_nothing(
    node: &SyntaxNode,
    body: &SyntaxNode,
    cx: &SemanticContext<'_>,
    declarations: &mut Option<DeclarationNodeTable>,
) -> bool {
    let Some(class) = body.parent().filter(|c| {
        matches!(
            c.kind(),
            SyntaxKind::KT_CLASS_DECL | SyntaxKind::KT_OBJECT_DECL
        )
    }) else {
        return false;
    };
    let Some(tid) = declared_class(cx, &class) else {
        return false;
    };
    let Some(item) = class_item_of(cx, tid) else {
        return false;
    };
    let declarations = declarations.get_or_insert_with(|| {
        let root = node.ancestors().last().unwrap_or_else(|| node.clone());
        DeclarationNodeTable::new(&root, Language::Kotlin)
    });
    let table = vlie_inference_bodies::override_table(cx.db(), cx.view(), tid);
    table
        .declared
        .iter()
        .zip(&table.overrides)
        .any(|(member, overrides)| {
            overrides.overridden.is_empty()
                && matches!(
                    item.members.get(member.index as usize),
                    Some(MemberItem::Method(f)) if declarations.get(f.ast_id) == Some(node)
                )
        })
}

/// The name of the Kotlin member that stands for the member `java` of a mapped
/// Java type and of every Java class below it. `Enum` has such members too, but
/// they are final.
fn mapped_member_name(java: &str) -> Option<&'static str> {
    Some(match java {
        "size" => "size",
        "length" => "length",
        "keySet" => "keys",
        "values" => "values",
        "entrySet" => "entries",
        "getMessage" => "message",
        "getCause" => "cause",
        "getKey" => "key",
        "getValue" => "value",
        "charAt" => "get",
        "byteValue" => "toByte",
        "shortValue" => "toShort",
        "intValue" => "toInt",
        "longValue" => "toLong",
        "floatValue" => "toFloat",
        "doubleValue" => "toDouble",
        "remove" => "removeAt",
        _ => return None,
    })
}

/// Whether `class` is a Kotlin type that a Java type stands for: a builtin, or
/// the Kotlin class of a mapped type.
fn stands_for_java_type(cx: &SemanticContext<'_>, class: TypeId<'_>) -> bool {
    let db = cx.db();
    vlie_declaration_index::is_kotlin_builtin(&class.fqn(db))
        || vlie_declaration_types::is_kotlin_mapped_type(db, TargetPlatform::Jvm, class)
}

/// K13005 and K13006, the rules of what a class inherits.
fn check_inherited<'db>(
    node: &SyntaxNode,
    class: TypeId<'db>,
    item: &ClassItem,
    table: &OverrideTable<'db>,
    cx: &SemanticContext<'db>,
    out: &mut Vec<Diagnostic>,
) {
    // The entries of an enum class are what has to implement its members, and
    // an `expect` class is no more than a promise.
    if !table.complete
        || matches!(item.kind, ClassKind::Enum | ClassKind::AnnotationDecl)
        || item.modifiers.contains(Modifiers::EXPECT)
    {
        return;
    }
    // Only a concrete class or object must implement what it inherits. The
    // Parcelize plugin generates the members of `Parcelable`.
    let concrete = item.kind != ClassKind::Interface
        && !item.modifiers.contains(Modifiers::ABSTRACT)
        && !item.modifiers.contains(Modifiers::SEALED);
    let must_implement = concrete
        && !item
            .annotations
            .iter()
            .any(|a| a.simple_name_is("Parcelize"));

    let mut missing = None;
    let mut concrete_names = None;
    // Two delegates that both have the member hide every other conflict,
    // unless comparing the delegate against another member was undecided
    // (for instance, an own declaration with an unresolved parameter type
    // that may override both delegates).
    let mut conflict = table
        .delegated
        .iter()
        .find(|d| d.ambiguous && !d.uncertain)
        .map(|d| &d.member);
    for slot in table
        .slots
        .iter()
        .filter(|slot| !slot.declared && !slot.uncertain)
    {
        // A Java superclass implements the Kotlin types it maps to by its own
        // methods, so only its Java members are read. A mapped type can be a
        // nested class, `MutableMap.MutableEntry`, which no builtin models.
        let members = slot
            .members
            .iter()
            .map(|&m| &table.inherited[m])
            .filter(|m| {
                !(m.inaccessible && !m.is_abstract)
                    && !(m.mapped && m.is_abstract)
                    && (!table.java_superclass || !stands_for_java_type(cx, m.owner))
            });
        let mut class_concrete = false;
        let mut class_abstract = None;
        let mut required = Vec::new();
        let mut implemented = Vec::new();
        for member in members {
            match (member.in_interface, member.is_abstract) {
                (true, true) => required.push(member),
                (true, false) => implemented.push(member),
                (false, true) => {
                    class_abstract.get_or_insert(member);
                }
                (false, false) => class_concrete = true,
            }
        }
        // Two implementations conflict, and so do one of an interface and an
        // abstract member of another: neither says what the class inherits.
        let from_interface = |members: &[&TableMember<'_>]| {
            members.iter().any(|member| {
                !vlie_inference_bodies::class_settles_arguments(
                    cx.db(),
                    cx.view(),
                    class,
                    member.owner,
                )
            })
        };
        let collide = usize::from(class_concrete) + implemented.len() > 1
            || !implemented.is_empty()
                && !required.is_empty()
                && from_interface(&implemented)
                && from_interface(&required);
        if collide {
            // A class that can leave members open leaves it to its subclass.
            if class_abstract.is_none() || concrete {
                conflict.get_or_insert(&table.inherited[slot.members[0]]);
            }
            continue;
        }
        let unimplemented = if class_concrete {
            None
        } else {
            class_abstract.or_else(|| required.first().copied().filter(|_| implemented.is_empty()))
        };
        if let Some(member) = unimplemented {
            // Only a method that a mapped type declares has a Kotlin member
            // for it: `java.util.AbstractCollection.size`, but no `size` of
            // an unrelated Java type.
            let mapped = mapped_member_name(member.name.as_str()).filter(|_| {
                member.is_java
                    && table
                        .inherited
                        .iter()
                        .any(|other| other.mapped && other.name == member.name)
            });
            let stands = mapped.is_some_and(|kotlin| {
                concrete_names
                    .get_or_insert_with(|| {
                        members_of(table)
                            .filter_map(|(_, m)| (!m.is_abstract).then_some(m.name.as_str()))
                            .collect::<FxHashSet<_>>()
                    })
                    .contains(kotlin)
            });
            if !stands {
                missing.get_or_insert(member);
            }
        }
    }

    let name_node = node.children().find(|c| c.kind() == SyntaxKind::KT_NAME);
    let range = match &name_node {
        Some(name_node) => name_node.text_range(),
        // An unnamed companion object is reported at its `object` keyword.
        None => node
            .children_with_tokens()
            .find(|e| e.kind() == SyntaxKind::KT_OBJECT_KW)
            .map_or_else(|| node.text_range(), |e| e.text_range()),
    };
    let class_name = name_node
        .as_ref()
        .and_then(last_ident)
        .unwrap_or_else(|| SmolStr::new_static("Companion"));
    if let Some(member) = missing.filter(|_| must_implement) {
        out.push(Diagnostic::with_args(
            DiagnosticKind::KAbstractMemberNotImplemented,
            range,
            [class_name.clone(), SmolStr::new(member.name.as_str())],
        ));
    }
    if let Some(member) = conflict {
        out.push(Diagnostic::with_args(
            DiagnosticKind::KInheritedMemberConflict,
            range,
            [class_name, SmolStr::new(member.name.as_str())],
        ));
    }
}
