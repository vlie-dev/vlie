// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Validation and atomic application of plugin outputs onto Java class items.

use std::sync::Arc;

use rustc_hash::FxHashMap;
use smol_str::SmolStr;
use vlie_extension_abi::{self as api, Member};

use crate::api_model::{FileContext, annotation_decl};
use vlie_declaration_types::ItemLoc;
use vlie_item_tree::item_tree::{
    Annotation, ClassItem, ClassKind, FileAstId, MemberItem, Modifiers, Name, TypeRef, Visibility,
};

use super::convert::{Cause, cause_of, item_annotations, member_item, type_ref, visibility};
use super::erasure::{ClassScopes, clashes};
use super::host::PluginOutputs;
use super::{
    ClassFact, ExtensionFact, ExtensionFailure, ExtensionReport, MemberExtras,
    PluginConstructorInit, SyntheticMember,
};

/// Accumulated side records produced while applying plugin outputs to a file.
#[derive(Default)]
pub(super) struct Extended {
    pub(super) synthetic: Vec<SyntheticMember>,
    pub(super) failures: Vec<ExtensionFailure>,
    pub(super) facts: Vec<ExtensionFact>,
    pub(super) reports: Vec<ExtensionReport>,
}

/// Apply the computed plugin outputs to `class` at `loc`, processing nested
/// classes first. A class is copied only when a plugin changes it, so a class
/// no plugin touches stays shared with the item tree (ADR-0862 step 4).
pub(super) fn extend_class(
    class: &mut Arc<ClassItem>,
    loc: &ItemLoc,
    extensions: &[(&SmolStr, &PluginOutputs)],
    file: &FileContext<'_>,
    out: &mut Extended,
) {
    let Some(name) = class.name.clone() else {
        return;
    };
    for index in 0..class.members.len() {
        let MemberItem::Nested(original) = &class.members[index] else {
            continue;
        };
        let mut nested = Arc::clone(original);
        extend_class(
            &mut nested,
            &loc.clone().nested(index as u32),
            extensions,
            file,
            out,
        );
        if !Arc::ptr_eq(&nested, original) {
            Arc::make_mut(class).members[index] = MemberItem::Nested(nested);
        }
    }

    let original = Arc::clone(class);
    for (id, outputs) in extensions {
        let Some(result) = outputs.get(loc) else {
            continue;
        };
        let message = match result {
            Ok(output) => match Checked::of(&original, class, output.clone(), file) {
                Ok(checked) => {
                    if checked.changes_class() {
                        checked.apply(Arc::make_mut(class), &original, loc, id, file, out);
                    } else {
                        checked.record_only(class, loc, id, out);
                    }
                    continue;
                }
                Err(message) => message,
            },
            Err(failure) => failure.to_string(),
        };
        out.failures.push(ExtensionFailure {
            class: class.ast_id,
            class_name: name.as_str().into(),
            extension: (*id).clone(),
            message,
        });
    }
}

/// A change a plugin asked for to a source declaration, checked against the
/// class.
struct Modification {
    /// The member's slot, `None` for the class.
    slot: Option<usize>,
    visibility: Option<Visibility>,
    is_static: Option<bool>,
    is_final: Option<bool>,
    /// A field's new type (ADR-0688).
    ty: Option<TypeRef>,
    /// Annotations appended to the declaration (ADR-0688).
    annotations: Vec<Annotation>,
}

fn apply_modifier_flags(
    mut mods: Modifiers,
    is_static: Option<bool>,
    is_final: Option<bool>,
) -> Modifiers {
    for (flag, set) in [(Modifiers::STATIC, is_static), (Modifiers::FINAL, is_final)] {
        match set {
            Some(true) => mods |= flag,
            Some(false) => mods = Modifiers(mods.0 & !flag.0),
            None => {}
        }
    }
    mods
}

fn validate_modified_modifiers(
    class: &ClassItem,
    target: Option<(usize, Option<&MemberItem>)>,
    next_mods: Modifiers,
) -> Result<(), String> {
    match target {
        None => {
            let abstract_like = next_mods.contains(Modifiers::ABSTRACT)
                || matches!(class.kind, ClassKind::Interface | ClassKind::AnnotationDecl);
            if abstract_like && next_mods.contains(Modifiers::FINAL) {
                let name = class.name.as_ref().map_or("", Name::as_str);
                return Err(format!(
                    "modify makes class `{name}` both abstract and final"
                ));
            }
        }
        Some((_, Some(MemberItem::Method(method)))) => {
            if next_mods.contains(Modifiers::ABSTRACT)
                && (next_mods.contains(Modifiers::FINAL) || next_mods.contains(Modifiers::STATIC))
            {
                return Err(format!(
                    "modify makes method `{}` abstract and also final or static",
                    method.name
                ));
            }
        }
        Some((_, Some(MemberItem::Nested(nested)))) => {
            let abstract_like = next_mods.contains(Modifiers::ABSTRACT)
                || matches!(
                    nested.kind,
                    ClassKind::Interface | ClassKind::AnnotationDecl
                );
            if abstract_like && next_mods.contains(Modifiers::FINAL) {
                let name = nested.name.as_ref().map_or("", Name::as_str);
                return Err(format!(
                    "modify makes nested class `{name}` both abstract and final"
                ));
            }
        }
        _ => {}
    }
    Ok(())
}

/// The index among `annotations` of the one whose qualified name is `name`,
/// which the plugin's `what` names.
fn annotation_index(
    annotations: &[Annotation],
    name: &str,
    file: &FileContext<'_>,
    what: &str,
) -> Result<u32, String> {
    annotations
        .iter()
        .position(|a| annotation_decl(a, file).qualified_name.as_deref() == Some(name))
        .map(|i| i as u32)
        .ok_or_else(|| {
            format!("{what} names annotation `{name}`, which the declaration doesn't carry")
        })
}

/// The checked field assignments of a plugin constructor `c` of `class`,
/// or `None` when the plugin names none (ADR-0694).
fn constructor_init(
    cause_owner: &ClassItem,
    declared_members: &[MemberItem],
    generated_members: &[MemberItem],
    c: &api::ConstructorOut,
    file: &FileContext<'_>,
) -> Result<Option<PluginConstructorInit>, String> {
    let Some(assigns) = &c.assigns else {
        if c.origin.is_some() {
            return Err("a constructor names an origin but no assigned fields".into());
        }
        return Ok(None);
    };
    for name in assigns {
        let declared = declared_members
            .iter()
            .chain(generated_members)
            .any(|m| matches!(m, MemberItem::Field(f) if f.name.as_str() == name.as_str()));
        if !declared {
            return Err(format!(
                "a constructor assigns `{name}`, which is no field of the class"
            ));
        }
    }
    let cause = cause_of(cause_owner, c.cause.as_ref())?;
    let origin = c
        .origin
        .as_deref()
        .map(|name| annotation_index(cause.annotations, name, file, "a constructor"))
        .transpose()?;
    Ok(Some(PluginConstructorInit {
        assigns: assigns.iter().cloned().collect(),
        origin,
    }))
}

/// Checks constructor initialization throughout a converted output, against
/// the class that will contain the constructor. Causes always name source
/// declarations of the class the plugin read.
fn check_initialization(
    cause_owner: &ClassItem,
    declared: &[MemberItem],
    generated: &[MemberItem],
    output: &Member,
    item: &MemberItem,
    extras: &mut MemberExtras,
    file: &FileContext<'_>,
) -> Result<(), String> {
    match (output, item) {
        (Member::Constructor(c), _) => {
            extras.constructor_init = constructor_init(cause_owner, declared, generated, c, file)?;
        }
        (Member::NestedClass(n), MemberItem::Nested(class)) => {
            let existing = declared
                .iter()
                .find_map(|member| match member {
                    MemberItem::Nested(old) if old.name == class.name && old.kind == class.kind => {
                        Some(old.members.as_ref())
                    }
                    _ => None,
                })
                .unwrap_or_default();
            for ((output, item), extras) in n
                .members
                .iter()
                .zip(class.members.iter())
                .zip(extras.members.iter_mut())
            {
                check_initialization(
                    cause_owner,
                    existing,
                    &class.members,
                    output,
                    item,
                    extras,
                    file,
                )?;
            }
        }
        _ => {}
    }
    Ok(())
}

/// A report checked against the class: the declaration it names and the
/// index of its annotation the report is at, if one.
struct CheckedReport {
    at: FileAstId,
    component: Option<u32>,
    annotation: Option<u32>,
    message: String,
    error: bool,
}

/// One call's output, every value checked, so it applies whole or not at
/// all (REQ-1448).
struct Checked {
    /// Each member with what it carries besides its declaration.
    members: Vec<(MemberItem, MemberExtras)>,
    modifications: Vec<Modification>,
    facts: Vec<ClassFact>,
    reports: Vec<CheckedReport>,
}

impl Checked {
    /// Checks `output` against `class`, the class the plugin read, so what an
    /// earlier plugin added to it, which `extended` has, can't make a slot or
    /// a name valid.
    fn of(
        class: &ClassItem,
        extended: &ClassItem,
        output: api::PluginOutput,
        file: &FileContext<'_>,
    ) -> Result<Checked, String> {
        let members = output
            .members
            .iter()
            .map(|m| {
                let (item, mut extras) = member_item(class, m, class.kind)?;
                check_initialization(class, &class.members, &[], m, &item, &mut extras, file)?;
                Ok((item, extras))
            })
            .collect::<Result<Vec<_>, String>>()?;
        let mut checked = Checked {
            members,
            modifications: Vec::new(),
            facts: Vec::new(),
            reports: Vec::new(),
        };
        let mut effective_modifiers: FxHashMap<Option<usize>, Modifiers> = FxHashMap::default();
        for fact in output.facts {
            match fact {
                api::Fact::AddSupertype(_) => {
                    return Err("add_supertype output is unsupported".into());
                }
                api::Fact::SynthesizeCompanion(_) => {
                    return Err("synthesize_companion output is unsupported".into());
                }
                api::Fact::SynthesizeObject { .. } => {
                    return Err("synthesize_object output is unsupported".into());
                }
                api::Fact::SynthesizeTopLevel(_) => {
                    return Err("synthesize_top_level output is unsupported".into());
                }
                api::Fact::Modify {
                    modality,
                    slot,
                    access,
                    is_static,
                    is_final,
                    ty,
                    annotations,
                } => {
                    if modality.is_some() || access == Some(api::Access::Internal) {
                        return Err(
                            "modify output with Kotlin modality or access is unsupported".into(),
                        );
                    }
                    let slot = slot.map(|s| s as usize);
                    // An earlier plugin's change to a modifier stands.
                    let target = slot.map(|at| {
                        let declared = at < class.members.len();
                        (at, declared.then(|| &extended.members[at]))
                    });
                    let base_mods = match target {
                        None => extended.modifiers,
                        Some((_, Some(MemberItem::Field(field)))) => field.modifiers,
                        Some((_, Some(MemberItem::Method(method)))) => method.modifiers,
                        Some((_, Some(MemberItem::Nested(nested)))) => nested.modifiers,
                        Some((_, Some(MemberItem::Constructor(ctor))))
                            if is_static.is_none() && is_final.is_none() =>
                        {
                            ctor.modifiers
                        }
                        Some((at, _)) => {
                            return Err(format!(
                                "modify names slot {at}, which no field, method or nested \
                                 type of the class holds"
                            ));
                        }
                    };
                    let current_mods = effective_modifiers.get(&slot).copied().unwrap_or(base_mods);
                    let next_mods = apply_modifier_flags(current_mods, is_static, is_final);
                    validate_modified_modifiers(class, target, next_mods)?;
                    effective_modifiers.insert(slot, next_mods);
                    let ty = match (&ty, target) {
                        (Some(ty), Some((_, Some(MemberItem::Field(_))))) => Some(type_ref(ty)?),
                        (Some(_), _) => {
                            return Err(
                                "modify changes a type, which only a field's slot may".into()
                            );
                        }
                        (None, _) => None,
                    };
                    checked.modifications.push(Modification {
                        slot,
                        visibility: access.map(visibility),
                        is_static,
                        is_final,
                        ty,
                        annotations: item_annotations(&annotations).into_vec(),
                    });
                }
                api::Fact::SneakyThrows { slot, types } => {
                    match class.members.get(slot as usize) {
                        Some(MemberItem::Method(_) | MemberItem::Constructor(_)) => {}
                        _ => {
                            return Err(format!(
                                "sneaky_throws names slot {slot}, which no method or \
                                 constructor of the class holds"
                            ));
                        }
                    }
                    checked.facts.push(ClassFact::SneakyThrows {
                        slot,
                        types: types.iter().map(type_ref).collect::<Result<_, _>>()?,
                    });
                }
                api::Fact::ExtensionMethods {
                    types,
                    suppress_base_methods,
                } => {
                    checked.facts.push(ClassFact::ExtensionMethods {
                        types: types.iter().map(type_ref).collect::<Result<_, _>>()?,
                        suppress_base_methods,
                    });
                }
                api::Fact::ReportUses {
                    name,
                    message,
                    error,
                } => {
                    checked.facts.push(ClassFact::ReportUses {
                        name,
                        message,
                        error,
                    });
                }
                api::Fact::Delegate {
                    field,
                    types,
                    excludes,
                } => {
                    let Some(slot) = class.members.iter().position(
                        |m| matches!(m, MemberItem::Field(f) if f.name.as_str() == field.as_str()),
                    ) else {
                        return Err(format!(
                            "delegate names `{field}`, which is no field of the class"
                        ));
                    };
                    checked.facts.push(ClassFact::Delegate {
                        field_slot: slot as u32,
                        types: types.iter().map(type_ref).collect::<Result<_, _>>()?,
                        excludes: excludes.iter().map(type_ref).collect::<Result<_, _>>()?,
                    });
                }
                api::Fact::Report {
                    message,
                    cause,
                    error,
                    slot,
                    annotation,
                } => {
                    let member = |at, annotations| Cause {
                        at,
                        component: None,
                        annotations,
                    };
                    let cause = match (slot, &cause) {
                        (Some(_), Some(_)) => {
                            return Err("a report names both a cause and a slot".into());
                        }
                        (Some(slot), None) => match class.members.get(slot as usize) {
                            Some(MemberItem::Field(f)) => member(f.ast_id, &f.annotations),
                            Some(MemberItem::Method(m)) => member(m.ast_id, &m.annotations),
                            Some(MemberItem::Constructor(c)) => member(c.ast_id, &c.annotations),
                            Some(MemberItem::Nested(n)) => member(n.ast_id, &n.annotations),
                            _ => {
                                return Err(format!(
                                    "report names slot {slot}, which no member of the class holds"
                                ));
                            }
                        },
                        (None, cause) => cause_of(class, cause.as_ref())?,
                    };
                    let annotation = annotation
                        .map(|name| annotation_index(cause.annotations, &name, file, "report"))
                        .transpose()?;
                    checked.reports.push(CheckedReport {
                        at: cause.at,
                        component: cause.component,
                        annotation,
                        message,
                        error,
                    });
                }
            }
        }
        Ok(checked)
    }

    fn apply(
        self,
        class: &mut ClassItem,
        original: &ClassItem,
        loc: &ItemLoc,
        extension: &str,
        file: &FileContext<'_>,
        out: &mut Extended,
    ) {
        let mut retyped_slots: Vec<usize> = Vec::new();
        for m in self.modifications {
            let (vis, mods, annotations) = match m.slot {
                None => (
                    &mut class.visibility,
                    &mut class.modifiers,
                    &mut class.annotations,
                ),
                Some(at) => match &mut class.members[at] {
                    MemberItem::Field(f) => {
                        if let Some(ty) = m.ty {
                            f.type_ref = ty;
                            if !retyped_slots.contains(&at) {
                                retyped_slots.push(at);
                            }
                        }
                        (&mut f.visibility, &mut f.modifiers, &mut f.annotations)
                    }
                    MemberItem::Method(f) => {
                        (&mut f.visibility, &mut f.modifiers, &mut f.annotations)
                    }
                    MemberItem::Constructor(c) => {
                        (&mut c.visibility, &mut c.modifiers, &mut c.annotations)
                    }
                    MemberItem::Nested(n) => {
                        let n = Arc::make_mut(n);
                        (&mut n.visibility, &mut n.modifiers, &mut n.annotations)
                    }
                    _ => continue,
                },
            };
            if !m.annotations.is_empty() {
                let mut all = std::mem::take(annotations).into_vec();
                all.extend(m.annotations);
                *annotations = all.into_boxed_slice();
            }
            if let Some(v) = m.visibility {
                *vis = v;
            }
            *mods = apply_modifier_flags(*mods, m.is_static, m.is_final);
        }
        record_facts_and_reports(self.facts, self.reports, class.ast_id, loc, extension, out);
        for at in retyped_slots {
            out.facts.retain(|fact| {
                !(fact.class == *loc
                    && matches!(
                        fact.fact,
                        ClassFact::RetypedField { field_slot } if field_slot == at as u32
                    ))
            });
            let original_ty = original.members.get(at).and_then(|member| match member {
                MemberItem::Field(field) => Some(&field.type_ref),
                _ => None,
            });
            let current_ty = class.members.get(at).and_then(|member| match member {
                MemberItem::Field(field) => Some(&field.type_ref),
                _ => None,
            });
            if let (Some(orig), Some(curr)) = (original_ty, current_ty)
                && curr != orig
            {
                out.facts.push(ExtensionFact {
                    class: loc.clone(),
                    class_id: class.ast_id,
                    extension: extension.into(),
                    fact: ClassFact::RetypedField {
                        field_slot: at as u32,
                    },
                });
            }
        }
        let scopes = ClassScopes::at(file, loc, class);
        append(
            class,
            loc,
            extension,
            self.members.into_iter(),
            false,
            &MergeContext {
                file,
                scopes: &scopes,
            },
            out,
        );
    }

    /// Whether applying this output changes the class itself, and not only
    /// the facts and reports recorded beside it.
    fn changes_class(&self) -> bool {
        !self.members.is_empty() || !self.modifications.is_empty()
    }

    /// Records the facts and reports of an output that changes nothing in
    /// the class, so the class stays shared with the item tree.
    fn record_only(self, class: &ClassItem, loc: &ItemLoc, extension: &str, out: &mut Extended) {
        debug_assert!(!self.changes_class());
        record_facts_and_reports(self.facts, self.reports, class.ast_id, loc, extension, out);
    }
}

/// Records a plugin's facts about the class `class_id` at `loc` and the
/// reports it made.
fn record_facts_and_reports(
    facts: Vec<ClassFact>,
    reports: Vec<CheckedReport>,
    class_id: FileAstId,
    loc: &ItemLoc,
    extension: &str,
    out: &mut Extended,
) {
    for fact in facts {
        out.facts.push(ExtensionFact {
            class: loc.clone(),
            class_id,
            extension: extension.into(),
            fact,
        });
    }
    for r in reports {
        out.reports.push(ExtensionReport {
            at: r.at,
            component: r.component,
            annotation: r.annotation,
            extension: extension.into(),
            message: r.message,
            error: r.error,
        });
    }
}

struct MergeContext<'a, 'db> {
    file: &'a FileContext<'db>,
    scopes: &'a ClassScopes,
}

/// Appends `items` to `class` and records each one. A nested class whose
/// name and kind the class already declares adds its members to that class,
/// less those that clash with a member there, which `merging` says `class`
/// is.
fn append(
    class: &mut ClassItem,
    loc: &ItemLoc,
    extension: &str,
    items: impl Iterator<Item = (MemberItem, MemberExtras)>,
    merging: bool,
    context: &MergeContext<'_, '_>,
    out: &mut Extended,
) {
    let items: Vec<_> = items.collect();
    let scopes = context
        .scopes
        .with_members(items.iter().map(|(item, _)| item));
    let context = MergeContext {
        file: context.file,
        scopes: &scopes,
    };
    let mut members = std::mem::take(&mut class.members).into_vec();
    for (item, extras) in items {
        if merging
            && members
                .iter()
                .any(|m| clashes(context.file, context.scopes, m, &item))
        {
            continue;
        }
        let item = match item {
            MemberItem::Nested(new) => {
                let declared = members.iter_mut().enumerate().find_map(|(at, m)| match m {
                    MemberItem::Nested(old) if old.name == new.name && old.kind == new.kind => {
                        Some((at, old))
                    }
                    _ => None,
                });
                if let Some((at, old)) = declared {
                    let new = Arc::unwrap_or_clone(new);
                    let nested_scope = context.scopes.nested(old);
                    append(
                        Arc::make_mut(old),
                        &loc.clone().nested(at as u32),
                        extension,
                        new.members
                            .into_vec()
                            .into_iter()
                            .zip(nested_extras(extras.members)),
                        true,
                        &MergeContext {
                            file: context.file,
                            scopes: &nested_scope,
                        },
                        out,
                    );
                    continue;
                }
                MemberItem::Nested(new)
            }
            item => item,
        };
        record(loc, members.len() as u32, extension, &item, extras, out);
        members.push(item);
    }
    class.members = members.into_boxed_slice();
}

/// Records `item`, a plugin member appended at `member_index` of the class
/// at `class`, with `extras`, and, when it is a nested class, each of its
/// members at every depth, so a constant of a field in a nested class of a
/// nested class reaches Java analysis as one in the class itself does.
fn record(
    class: &ItemLoc,
    member_index: u32,
    extension: &str,
    item: &MemberItem,
    extras: MemberExtras,
    out: &mut Extended,
) {
    let MemberExtras {
        constructor_init,
        constant,
        members,
    } = extras;
    if let MemberItem::Nested(nested) = item {
        let loc = class.clone().nested(member_index);
        for ((index, member), extras) in nested
            .members
            .iter()
            .enumerate()
            .zip(nested_extras(members))
        {
            record(&loc, index as u32, extension, member, extras, out);
        }
    }
    out.synthetic.push(SyntheticMember {
        class: class.clone(),
        member_index,
        extension: extension.into(),
        cause: member_ast_id(item),
        constructor_init,
        constant,
    });
}

/// `members`, the extras of each plugin member of a nested class, then empty
/// ones for the enum methods the nested class gains, which have none.
fn nested_extras(members: Vec<MemberExtras>) -> impl Iterator<Item = MemberExtras> {
    members
        .into_iter()
        .chain(std::iter::repeat_with(MemberExtras::default))
}

fn member_ast_id(member: &MemberItem) -> FileAstId {
    match member {
        MemberItem::Method(m) => m.ast_id,
        MemberItem::Field(f) => f.ast_id,
        MemberItem::Property(p) => p.ast_id,
        MemberItem::Constructor(c) => c.ast_id,
        MemberItem::EnumConstant(e) => e.ast_id,
        MemberItem::Initializer(i) => i.ast_id,
        MemberItem::Nested(n) => n.ast_id,
        MemberItem::TypeAlias(t) => t.ast_id,
    }
}
