// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK method table: a matching facility that names a JDK method by its
//! resolved identity, never by a spelled type name.
//!
//! An entry names the owner's binary name, the method name, the erasures of
//! its parameter types, the release that gates it and the receiver rule. A
//! call matches when the method `vlie-inference-bodies` resolved it to has that name
//! and those erasures and its declaring class is the entry's owner or, when
//! the rule allows subtypes, a subtype of it. A user class named `String`
//! has another binary name and never matches, however the call spells the
//! type.
//!
//! A constructor is an entry named [`vlie_item_tree::CONSTRUCTOR_NAME`], and a call
//! that creates an object matches by the constructor it resolved to.
//!
//! The table holds identity and release only. Whether a JDK method is free
//! of side effects, and the role a collection method plays, belong to the
//! domain tables that need them.

use rustc_hash::FxHashSet;
use vlie_core::{JavaVersion, KotlinVersion, Language, TargetPlatform};
use vlie_declaration_index::ClassViewKey;
use vlie_hir_queries::{DefId, DefKind, MemberId};
use vlie_salsa::{Db, SourceFile, TypeId};

/// What the declaring class of a matched callee may be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Receiver {
    /// The entry's owner itself: an override in a subtype is another method.
    Exact,
    /// The entry's owner or any subtype: an override of the method in user
    /// code, which has the entry's parameter types as seen from its class,
    /// matches too.
    AnySubtype,
}

/// The versions a call is gated by: the Java release for a Java call and
/// the Kotlin API version for a Kotlin one.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct TargetRelease {
    pub java: JavaVersion,
    /// The configured `-api-version`, or the language version when none is
    /// configured.
    pub kotlin_api: KotlinVersion,
}

impl TargetRelease {
    /// Read the target Java and Kotlin API releases of the file.
    pub fn of_file(db: &dyn Db, file: SourceFile) -> TargetRelease {
        let id = file.file_id(db);
        TargetRelease {
            java: vlie_salsa::resolve_target_versions(db, id).java,
            kotlin_api: vlie_salsa::kotlin_api_version(db, id),
        }
    }
}

/// The release from which an entry's API is available to a call, one bound
/// per language the call can be written in. `None` leaves a language
/// ungated.
#[derive(Copy, Clone, Debug, Default, PartialEq, Eq)]
pub struct Availability {
    /// The first Java release a Java call may use the entry under.
    pub java: Option<JavaVersion>,
    /// The first Kotlin API version a Kotlin call may use the entry under.
    pub kotlin: Option<KotlinVersion>,
}

impl Availability {
    /// An entry available under every release.
    pub const ALWAYS: Availability = Availability {
        java: None,
        kotlin: None,
    };

    /// An entry whose Java calls need release `java`.
    pub const fn java(java: u8) -> Availability {
        Availability {
            java: Some(JavaVersion(java)),
            kotlin: None,
        }
    }

    /// Whether a call written in `language` is in range under `release`.
    pub fn permits(&self, language: Language, release: &TargetRelease) -> bool {
        match language {
            Language::Java => self.java.is_none_or(|since| release.java >= since),
            Language::Kotlin | Language::KotlinScript => {
                self.kotlin.is_none_or(|since| release.kotlin_api >= since)
            }
            _ => true,
        }
    }
}

/// One JDK method an advisory check matches.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub struct JdkMethod {
    /// The declaring class's binary name, `java.util.Map$Entry`.
    pub owner: &'static str,
    /// The method's simple name.
    pub name: &'static str,
    /// The erasures of the parameter types by canonical name, a primitive by
    /// its Java keyword: `int`, `java.lang.CharSequence`, `char[]`. A type
    /// variable is its bound's erasure, `java.lang.Object` for `E`.
    pub params: &'static [&'static str],
    /// The release that gates the replacement the check suggests.
    pub since: Availability,
    /// Which declaring classes of a callee the entry accepts.
    pub receiver: Receiver,
}

/// Reads a resolved call's callee as the view of its file reads it.
pub struct Lookup<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    platform: TargetPlatform,
}

impl<'db> Lookup<'db> {
    /// A lookup using the class view and platform of the given file.
    pub fn of_file(db: &'db dyn Db, file: SourceFile) -> Self {
        let view = ClassViewKey::of_file(db, file.file_id(db));
        Self {
            db,
            view,
            platform: view.target_platform(db),
        }
    }

    /// The name of the method `member` is, in the declaration the view reads;
    /// a local or anonymous class's methods are in its lowering-time record.
    pub fn method_name(&self, member: MemberId<'db>) -> Option<String> {
        let declared = vlie_declaration_index::type_decl_in(self.db, self.view, member.owner)
            .member(self.db, member.index)
            .map(|decl| decl.name.to_string());
        declared.or_else(|| {
            vlie_hir_queries::local_or_anon_member_method(self.db, member.owner, member.index)
                .map(|f| f.name.to_string())
        })
    }

    /// The binary name of `tid`, a Kotlin type the JVM maps under its JVM
    /// name.
    /// The resolved binary class name (empty for anonymous classes).
    pub fn binary_name(&self, tid: TypeId<'db>) -> String {
        let fqn = tid.fqn(self.db);
        let dotted = if fqn.package.is_empty() {
            fqn.class_path.join(".")
        } else {
            format!("{}.{}", fqn.package, fqn.class_path.join("."))
        };
        let mapped = vlie_declaration_types::jvm_mapped_name(&dotted, self.platform);
        if mapped == dotted {
            return vlie_analysis_compilation::class_files::binary_name(self.db, tid);
        }
        // A mapped name is dotted: its package is the lowercase segments.
        let (package, classes): (Vec<&str>, Vec<&str>) = {
            let mut classes_started = false;
            let mut package = Vec::new();
            let mut classes = Vec::new();
            for segment in mapped.split('.') {
                classes_started |= segment.starts_with(|c: char| c.is_ascii_uppercase());
                if classes_started {
                    classes.push(segment);
                } else {
                    package.push(segment);
                }
            }
            (package, classes)
        };
        format!("{}.{}", package.join("."), classes.join("$"))
    }

    /// The erasures of the method at `index` of `owner`, read as a member of
    /// `class`, spelled as [`JdkMethod::params`] spells them.
    fn params(&self, class: TypeId<'db>, owner: TypeId<'db>, index: u32) -> Option<Box<[String]>> {
        let erased =
            vlie_inference_bodies::erased_parameter_names(self.db, self.view, class, owner, index)?;
        Some(erased.iter().map(|name| java_spelling(name)).collect())
    }

    /// `class` or its supertype whose binary name is `owner`.
    fn declaring_class(&self, class: TypeId<'db>, owner: &str) -> Option<TypeId<'db>> {
        let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
        let mut stack = vec![class];
        while let Some(next) = stack.pop() {
            if !seen.insert(next) {
                continue;
            }
            if self.binary_name(next) == owner {
                return Some(next);
            }
            stack.extend(vlie_inference_bodies::direct_supertypes(
                self.db, self.view, next,
            ));
        }
        None
    }

    /// Whether the method `member` is the entry's.
    fn is(&self, entry: &JdkMethod, member: MemberId<'db>) -> bool {
        let own = || self.params(member.owner, member.owner, member.index);
        let equals = |params: Option<Box<[String]>>| {
            params.is_some_and(|p| {
                p.iter()
                    .map(String::as_str)
                    .eq(entry.params.iter().copied())
            })
        };
        match entry.receiver {
            Receiver::Exact => self.binary_name(member.owner) == entry.owner && equals(own()),
            Receiver::AnySubtype => {
                let Some(sup) = self.declaring_class(member.owner, entry.owner) else {
                    return false;
                };
                if sup == member.owner {
                    return equals(own());
                }
                let Some(own) = own() else { return false };
                // The method an override overrides has the entry's erasures
                // as declared and the override's as `member.owner` reads it.
                vlie_declaration_index::type_decl_in(self.db, self.view, sup)
                    .members_by_name(self.db, &vlie_item_tree::Name::new(entry.name))
                    .iter()
                    .filter(|decl| {
                        matches!(
                            decl.kind,
                            vlie_declaration_types::MemberDeclKind::Method { .. }
                        )
                    })
                    .filter(|decl| equals(self.params(sup, sup, decl.member_index)))
                    .any(|decl| {
                        self.params(member.owner, sup, decl.member_index)
                            .is_some_and(|seen| seen == own)
                    })
            }
        }
    }
}

/// `name`, an erasure `vlie-inference-bodies` spells with a primitive's variant name
/// (`Int`, `Char[]`), in the Java spelling (`int`, `char[]`).
fn java_spelling(name: &str) -> String {
    let element = name.trim_end_matches("[]");
    let primitive = match element {
        "Boolean" => "boolean",
        "Byte" => "byte",
        "Short" => "short",
        "Int" => "int",
        "Long" => "long",
        "Float" => "float",
        "Double" => "double",
        "Char" => "char",
        _ => return name.to_owned(),
    };
    format!("{primitive}{}", &name[element.len()..])
}

/// Whether a class on the way from `class` up to the class whose binary name
/// is `owner`, the owner excluded, declares a method named `name`: such a
/// method may override the owner's, so a call of that name on `class` is not
/// the owner's call.
pub fn declared_below<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    class: TypeId<'db>,
    owner: &str,
    name: &str,
) -> bool {
    let lookup = Lookup::of_file(db, file);
    let name = vlie_item_tree::Name::new(name);
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(next) = stack.pop() {
        if !seen.insert(next) || lookup.binary_name(next) == owner {
            continue;
        }
        let declares = vlie_declaration_index::type_decl_in(db, lookup.view, next)
            .members_by_name(db, &name)
            .iter()
            .any(|decl| matches!(decl.kind, vlie_declaration_types::MemberDeclKind::Method { .. }))
            || vlie_hir_queries::local_or_anon_members(db, next).is_some_and(|members| {
                members.iter().any(
                    |m| matches!(m, vlie_item_tree::MemberItem::Method(method) if method.name == name),
                )
            });
        if declares {
            return true;
        }
        stack.extend(vlie_inference_bodies::direct_supertypes(
            db,
            lookup.view,
            next,
        ));
    }
    false
}

/// Whether a Java construct that needs `since` is in range for `file` under
/// its target versions.
pub fn available(db: &dyn Db, file: SourceFile, since: Availability) -> bool {
    since.permits(file.language(db), &TargetRelease::of_file(db, file))
}

/// The entry of `table` that the call resolved to `def` matches, for a call
/// in `file` under its target versions.
pub fn find_resolved<'db, 't>(
    db: &'db dyn Db,
    file: SourceFile,
    table: &'t [JdkMethod],
    def: &DefId<'db>,
) -> Option<&'t JdkMethod> {
    let (DefKind::Function(member) | DefKind::Constructor(member)) = def.kind else {
        return None;
    };
    let lookup = Lookup::of_file(db, file);
    let name = lookup.method_name(member)?;
    let language = file.language(db);
    let mut candidates = table.iter().filter(|entry| entry.name == name);
    let first = candidates.next()?;
    let release = TargetRelease::of_file(db, file);
    std::iter::once(first)
        .chain(candidates)
        .filter(|entry| entry.since.permits(language, &release))
        .find(|entry| lookup.is(entry, member))
}
