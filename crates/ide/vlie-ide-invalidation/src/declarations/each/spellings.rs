// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Source and JVM names used to find dependent declarations.

use smol_str::{SmolStr, format_smolstr};
use vlie_core::Language;
use vlie_item_tree::jvm_names::{self, Container};
use vlie_item_tree::{ClassItem, ClassKind, MemberItem, Modifiers};

use super::{Declared, DeclaredItem};

/// Compilation and facade names used by the dependent search, including
/// detached declarations from before an edit.
pub(crate) struct SpellingContext<'a> {
    pub(crate) language: Language,
    pub(crate) facade: Option<&'a SmolStr>,
    pub(crate) module: Option<&'a str>,
}

impl Declared<'_> {
    /// Every name another file can spell the declaration by, its own first:
    /// the JVM names of a Kotlin declaration, the Kotlin properties of a Java
    /// accessor, and the members generated from it. `facade` is the class
    /// that holds the file's top-level Kotlin declarations.
    pub(crate) fn spellings(&self, context: &SpellingContext<'_>) -> Vec<SmolStr> {
        let language = context.language;
        let mut names = vec![SmolStr::new(self.name.as_str())];
        match self.item {
            DeclaredItem::Type(class) => {
                names.extend(generated_methods(class));
                let components = class.record_components.iter();
                names.extend(components.map(|c| SmolStr::new(c.name.as_str())));
                if language.is_kotlin() {
                    names.extend(jvm_names::class(class).into_iter().map(|jvm| jvm.name));
                }
            }
            DeclaredItem::Function(function) => {
                names.extend(vlie_analysis_symbols::spelling::kotlin_properties(
                    function.name.as_str(),
                ));
                if language.is_kotlin() {
                    let jvm = jvm_names::function(function, self.container());
                    self.add_jvm_spellings(&mut names, jvm, context.module);
                }
            }
            DeclaredItem::Property(property) => {
                let jvm = jvm_names::property(property, self.container());
                self.add_jvm_spellings(&mut names, jvm, context.module);
            }
            DeclaredItem::Field(field) => {
                // An extension can generate a field's accessors, from an
                // annotation on the field or on its class.
                if self.may_generate_accessors(field) {
                    names.extend(generated_accessors(field.name.as_str()));
                }
            }
            DeclaredItem::EnumConstant => {
                // An exhaustive `switch` spells the other constants, and
                // neither the enum nor a constant it misses.
                if let Some(owner) = self.owner() {
                    names.extend(owner.members.iter().filter_map(|member| match member {
                        MemberItem::EnumConstant(c) => Some(SmolStr::new(c.name.as_str())),
                        _ => None,
                    }));
                }
            }
            DeclaredItem::Constructor(_) | DeclaredItem::Alias(_) | DeclaredItem::Other => {}
        }
        if self.owner().is_none()
            && matches!(
                self.item,
                DeclaredItem::Function(_) | DeclaredItem::Property(_)
            )
        {
            names.extend(context.facade.cloned());
        }
        names
    }

    /// Internal visibility can be inherited, and the detached before-text
    /// cannot ask the current JVM projection about its overridden member.
    /// Both base and possible suffixed names are conservative probes.
    pub(crate) fn may_have_module_suffix(&self) -> bool {
        use vlie_item_tree::Visibility;
        self.container() != Container::TopLevel
            && match self.item {
                DeclaredItem::Function(f) => {
                    f.visibility == Visibility::Internal
                        || f.modifiers.contains(Modifiers::INHERITED_VISIBILITY)
                }
                DeclaredItem::Property(p) => {
                    p.visibility == Visibility::Internal
                        || p.setter_visibility == Some(Visibility::Internal)
                        || p.modifiers.contains(Modifiers::OVERRIDE)
                }
                _ => false,
            }
    }

    fn add_jvm_spellings(
        &self,
        names: &mut Vec<SmolStr>,
        jvms: Vec<jvm_names::JvmName>,
        module: Option<&str>,
    ) {
        let module = module.filter(|_| self.may_have_module_suffix());
        for jvm in jvms {
            names.push(jvm.name.clone());
            if let Some(module) = module
                && !jvm.pinned
                && matches!(
                    jvm.kind,
                    jvm_names::JvmNameKind::Method
                        | jvm_names::JvmNameKind::Getter
                        | jvm_names::JvmNameKind::Setter
                )
            {
                names.push(format_smolstr!("{}${module}", jvm.name));
            }
        }
    }

    fn container(&self) -> Container {
        match self.owner().map(|owner| owner.kind) {
            None => Container::TopLevel,
            Some(ClassKind::Object) => Container::Object,
            Some(ClassKind::CompanionObject) => Container::Companion,
            Some(_) => Container::Class,
        }
    }
}

/// The instance methods the language generates for `class`: `copy` and each
/// `componentN` of a data class, and the accessors of a record. A static one,
/// such as an enum's `values`, is spelled with the class.
fn generated_methods(class: &ClassItem) -> impl Iterator<Item = SmolStr> {
    class.members.iter().filter_map(|member| match member {
        MemberItem::Method(f)
            if (f.ast_id == class.ast_id || member.is_generated())
                && !f.modifiers.contains(Modifiers::STATIC) =>
        {
            Some(SmolStr::new(f.name.as_str()))
        }
        _ => None,
    })
}

/// The accessors an extension can generate for a field `name`. A `boolean`
/// field `isOpen` gives `isOpen` and `setOpen`, and one of another type
/// `getIsOpen` and `setIsOpen`. The names don't depend on the type, which can
/// be what changed.
fn generated_accessors(name: &str) -> impl Iterator<Item = SmolStr> {
    let without_is = name
        .strip_prefix("is")
        .filter(|rest| rest.starts_with(|c: char| !c.is_ascii_lowercase()));
    [Some(name), without_is]
        .into_iter()
        .flatten()
        .flat_map(|base| {
            let mut chars = base.chars();
            let first = chars.next().map(|c| c.to_ascii_uppercase());
            let base: SmolStr = first.into_iter().chain(chars).collect();
            ["get", "is", "set", "with"].map(|prefix| format_smolstr!("{prefix}{base}"))
        })
}
