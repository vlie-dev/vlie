// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Declared-view symbol identities shared by analysis and editor features.

use std::sync::Arc;

use smol_str::SmolStr;
use vlie_hir_queries::{DefKind, MemberId};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_binary_declarations::kotlin_model::{JvmMemberSignature, KotlinMemberInfo, KotlinPropertyRole};
use vlie_binary_declarations::{ClassStub, MemberKind, MemberStub};

/// The type that declares a member, or the type itself.
pub fn owner_of<'db>(symbol: &DefKind<'db>) -> Option<TypeId<'db>> {
    match symbol {
        DefKind::Type(tid) => Some(*tid),
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => Some(m.owner),
        _ => None,
    }
}

/// The symbol `symbol`, which a reader in `view` resolved, as the editor
/// features name it: the declaration in the declared view (ADR-0679).
///
/// A member index belongs to the view that produced it, and a Java file
/// reads Kotlin source through its JVM projection, where a getter, a setter,
/// a static copy, an overload, a facade member or an `INSTANCE` field has an
/// index the Kotlin class doesn't give it. Every symbol an editor feature
/// takes from what a file resolved passes through here once, so definition,
/// find references, the usage index, hover and rename all read the Kotlin
/// declaration, in [`crate::navigation::symbol_view`], and compare symbols
/// from Java and Kotlin files alike.
pub fn declared_symbol<'db>(
    db: &'db dyn Db,
    view: vlie_declaration_index::ClassViewKey<'db>,
    symbol: &DefKind<'db>,
) -> DefKind<'db> {
    let member = match symbol {
        DefKind::Function(m)
        | DefKind::Field(m)
        | DefKind::Property(m)
        | DefKind::Constructor(m) => *m,
        _ => return *symbol,
    };
    if matches!(member.owner.origin(db), DeclOrigin::Bytecode) {
        let decl = vlie_declaration_index::type_decl_in(db, view, member.owner);
        if matches!(
            decl.kotlin_member(member.index),
            Some(vlie_binary_declarations::kotlin_model::KotlinMemberInfo::PropertyPart { .. })
        ) && let Some(copy) = decl.class_copy()
            && let Some(stub) = class_stub(db, copy.jar_index, &copy.class_path)
            && let Some(found) = stub.members.get(member.index as usize)
            && let Some((index, _)) = property_slot(&stub, found)
            && let Ok(index) = u32::try_from(index)
        {
            return DefKind::Property(MemberId::new(member.owner, index));
        }
    }
    // Only the JVM view of a Kotlin class differs from the declared one, and
    // there even a member at its own slot can change kind, a getter
    // standing for its property.
    if view.source_view() != vlie_declaration_index::SourceView::Jvm
        || !declared_in_kotlin_source(db, member.owner)
    {
        return *symbol;
    }
    match vlie_declaration_index::declared_member(db, view, member.owner, member.index) {
        vlie_declaration_index::DeclaredMember::Type(tid) => DefKind::Type(tid),
        vlie_declaration_index::DeclaredMember::Member { owner, index } => {
            match vlie_declaration_index::type_decl_in(db, view.declared(), owner).member(db, index) {
                Some(found) => member_symbol(owner, &found),
                None => *symbol,
            }
        }
    }
}

fn declared_in_kotlin_source(db: &dyn Db, tid: TypeId<'_>) -> bool {
    match tid.origin(db) {
        DeclOrigin::Source(file) => db.lookup_file(file).is_some_and(|source| {
            matches!(
                source.language(db),
                vlie_salsa::Language::Kotlin | vlie_salsa::Language::KotlinScript
            )
        }),
        _ => false,
    }
}

/// The symbol of `owner`'s member `found`, by the kind its declaration has.
pub fn member_symbol<'db>(owner: TypeId<'db>, found: &vlie_declaration_types::MemberDecl) -> DefKind<'db> {
    let id = MemberId::new(owner, found.member_index);
    match found.kind {
        vlie_declaration_types::MemberDeclKind::Method { .. } => DefKind::Function(id),
        vlie_declaration_types::MemberDeclKind::Constructor { .. } => DefKind::Constructor(id),
        vlie_declaration_types::MemberDeclKind::Property { .. } => DefKind::Property(id),
        vlie_declaration_types::MemberDeclKind::Field { .. } | vlie_declaration_types::MemberDeclKind::EnumConstant => {
            DefKind::Field(id)
        }
    }
}

/// The stub of the class file at `class_path` in the `jar_index`-th archive.
pub fn class_stub(db: &dyn Db, jar_index: u32, class_path: &SmolStr) -> Option<Arc<ClassStub>> {
    let classpath = db.classpath()?;
    let jar_id = classpath.jars(db).get(jar_index as usize)?.jar_id(db);
    let interned = vlie_salsa::InternedPath::new(db, class_path.clone());
    vlie_library_index::lookup_class_stub(db, jar_id, interned).filter(|stub| !stub.parse_failed())
}

/// One JVM role of a Kotlin metadata property.
pub struct PropertyAccessor<'a> {
    /// Signature from Kotlin metadata.
    pub signature: Option<&'a JvmMemberSignature>,
    /// Linked member name when metadata omits the signature.
    pub linked: Option<&'a str>,
    /// Accessor or backing-field role.
    pub role: KotlinPropertyRole,
}

/// The JVM accessors and backing field attached to a metadata property.
pub fn property_accessors(member: &MemberStub) -> Option<[PropertyAccessor<'_>; 3]> {
    let property = member.kotlin_info.as_ref()?.property()?;
    let MemberKind::Property {
        getter,
        setter,
        backing_field,
        ..
    } = &member.kind
    else {
        return None;
    };
    Some([
        PropertyAccessor {
            signature: property.jvm.getter.as_ref(),
            linked: getter.as_deref(),
            role: KotlinPropertyRole::Getter,
        },
        PropertyAccessor {
            signature: property.jvm.field.as_ref(),
            linked: backing_field.as_deref(),
            role: KotlinPropertyRole::BackingField,
        },
        PropertyAccessor {
            signature: property.jvm.setter.as_ref(),
            linked: setter.as_deref(),
            role: KotlinPropertyRole::Setter,
        },
    ])
}

/// The declared property of a JVM accessor or backing field, when unique.
pub fn property_of<'a>(stub: &'a ClassStub, member: &MemberStub) -> Option<&'a MemberStub> {
    property_slot(stub, member).map(|(_, property)| property)
}

/// Keep the slot alongside the unique declaration so a symbol lookup
/// need not scan the class again to recover the member index.
fn property_slot<'a>(stub: &'a ClassStub, member: &MemberStub) -> Option<(usize, &'a MemberStub)> {
    let Some(KotlinMemberInfo::PropertyPart { property, role }) = &member.kotlin_info else {
        return None;
    };
    let mut candidates = stub.members.iter().enumerate().filter(|(_, candidate)| {
        &candidate.name == property
            && property_accessors(candidate).is_some_and(|accessors| {
                accessors.iter().any(|accessor| {
                    &accessor.role == role
                        && (accessor.signature.is_some_and(|sig| {
                            sig.name == member.name && sig.desc == member.jvm_descriptor
                        }) || (accessor.signature.is_none()
                            && accessor.linked == Some(member.name.as_str())))
                })
            })
    });
    let found = candidates.next()?;
    candidates.next().is_none().then_some(found)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::Path;

    #[test]
    fn property_of_resolves_relocated_property_accessors_and_field() {
        let jar_path = Path::new(env!("CARGO_MANIFEST_DIR")).join(
            "../../../tests/crates/vlie-binary-library-tests/tests/fixtures/relocated-annotations.jar",
        );
        let file = std::fs::File::open(&jar_path).expect("fixture jar");
        let mut reader = vlie_binary_archives::JarReader::from_reader(file).expect("jar reader");
        let bytes = reader
            .read_class_bytes("shaded/ann/AnnotatedHolder.class")
            .expect("AnnotatedHolder class");
        let stub = vlie_class_file::parse_class_from_bytes(&bytes).expect("parse class stub");

        for part_name in ["getProp", "setProp", "prop"] {
            let part = stub
                .members
                .iter()
                .find(|m| {
                    m.name == part_name
                        && matches!(m.kotlin_info, Some(KotlinMemberInfo::PropertyPart { .. }))
                })
                .unwrap_or_else(|| panic!("expected PropertyPart {part_name}"));
            let owner = property_of(&stub, part)
                .unwrap_or_else(|| panic!("property_of must resolve relocated {part_name}"));
            assert_eq!(owner.name.as_str(), "prop");
            let (index, declaration) = property_slot(&stub, part).expect("unique property");
            assert!(std::ptr::eq(declaration, owner));
            assert!(std::ptr::eq(&stub.members[index], owner));
        }
    }
}
