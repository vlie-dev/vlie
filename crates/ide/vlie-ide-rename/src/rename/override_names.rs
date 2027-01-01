// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

use rustc_hash::FxHashMap;
use vlie_item_tree::jvm_names::{
    getter_name, kotlin_properties_of_java_setter, kotlin_property_of_java_getter, setter_name,
};

use super::*;

/// The new declared names of an override family. A Java accessor and a
/// Kotlin property share one property name but have distinct declarations.
pub(super) struct FamilyNames<'db> {
    requested: SmolStr,
    /// The new name of the Kotlin property, in a family with an accessor.
    property: Option<SmolStr>,
    mixed_names: FxHashMap<DefKind<'db>, SmolStr>,
}

impl<'db> FamilyNames<'db> {
    pub(super) fn new(
        db: &'db dyn Db,
        view: vlie_declaration_index::ClassViewKey<'db>,
        symbol: DefKind<'db>,
        family: &[DefKind<'db>],
        new_name: &str,
        language: Language,
    ) -> Result<Self, RenameError> {
        let mut names = Self {
            requested: new_name.into(),
            property: None,
            mixed_names: FxHashMap::default(),
        };
        let property = family.iter().find(|m| matches!(m, DefKind::Property(_)));
        let Some(property) =
            property.filter(|_| family.iter().any(|m| matches!(m, DefKind::Function(_))))
        else {
            return Ok(names);
        };
        let old = def_name(db, view, property).ok_or(RenameError::NoSymbol)?;
        // Both accessors can take context parameters and a receiver, so their
        // names tell them apart.
        let old_setter = setter_name(&old);
        let setter = |m: MemberId<'db>| {
            def_name(db, view, &DefKind::Function(m)).is_some_and(|name| name == old_setter)
        };
        let refusal = || RenameError::NotRenamable {
            reason: "an accessor override to a non-accessor name",
        };
        let property_name = match symbol {
            DefKind::Function(m) if setter(m) => {
                // The setter writes `name`, or `isName` where the getter is.
                let is_property = getter_name(&old) == old.as_str();
                kotlin_properties_of_java_setter(new_name)
                    .into_iter()
                    .nth(usize::from(is_property))
                    .ok_or_else(refusal)?
            }
            DefKind::Function(_) => kotlin_property_of_java_getter(new_name).ok_or_else(refusal)?,
            _ => new_name.to_owned(),
        };
        if let DefKind::Function(m) = symbol {
            let projected = if setter(m) {
                setter_name(&property_name)
            } else {
                getter_name(&property_name)
            };
            if projected != new_name {
                return Err(refusal());
            }
        }
        for member in family {
            let name: SmolStr = match (*member, symbol) {
                (DefKind::Function(m), DefKind::Function(selected))
                    if setter(m) == setter(selected) =>
                {
                    new_name.into()
                }
                (DefKind::Function(m), _) if setter(m) => setter_name(&property_name).into(),
                (DefKind::Function(_), _) => getter_name(&property_name).into(),
                _ => property_name.as_str().into(),
            };
            if !is_identifier(&name, declaring_language(db, member).unwrap_or(language)) {
                return Err(RenameError::InvalidName(name));
            }
            names.mixed_names.insert(*member, name);
        }
        names.property = Some(property_name.into());
        Ok(names)
    }

    /// The one name Kotlin uses every accessor of a mixed family by.
    pub(super) fn property(&self) -> Option<&SmolStr> {
        self.property.as_ref()
    }

    pub(super) fn after(&self, member: &DefKind<'db>) -> &str {
        self.mixed_names.get(member).unwrap_or(&self.requested)
    }
}
