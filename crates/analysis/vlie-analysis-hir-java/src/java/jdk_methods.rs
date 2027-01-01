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
pub(crate) enum Receiver {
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
pub(crate) struct TargetRelease {
    pub(crate) java: JavaVersion,
    /// The configured `-api-version`, or the language version when none is
    /// configured.
    pub(crate) kotlin_api: KotlinVersion,
}

impl TargetRelease {
    fn of_file(db: &dyn Db, file: SourceFile) -> TargetRelease {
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
pub(crate) struct Availability {
    /// The first Java release a Java call may use the entry under.
    pub(crate) java: Option<JavaVersion>,
    /// The first Kotlin API version a Kotlin call may use the entry under.
    pub(crate) kotlin: Option<KotlinVersion>,
}

impl Availability {
    /// An entry available under every release.
    pub(crate) const ALWAYS: Availability = Availability {
        java: None,
        kotlin: None,
    };

    /// An entry whose Java calls need release `java`.
    pub(crate) const fn java(java: u8) -> Availability {
        Availability {
            java: Some(JavaVersion(java)),
            kotlin: None,
        }
    }

    /// Whether a call written in `language` is in range under `release`.
    pub(crate) fn permits(&self, language: Language, release: &TargetRelease) -> bool {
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
pub(crate) struct JdkMethod {
    /// The declaring class's binary name, `java.util.Map$Entry`.
    pub(crate) owner: &'static str,
    /// The method's simple name.
    pub(crate) name: &'static str,
    /// The erasures of the parameter types by canonical name, a primitive by
    /// its Java keyword: `int`, `java.lang.CharSequence`, `char[]`. A type
    /// variable is its bound's erasure, `java.lang.Object` for `E`.
    pub(crate) params: &'static [&'static str],
    /// The release that gates the replacement the check suggests.
    pub(crate) since: Availability,
    /// Which declaring classes of a callee the entry accepts.
    pub(crate) receiver: Receiver,
}

/// Reads a resolved call's callee as the view of its file reads it.
struct Lookup<'db> {
    db: &'db dyn Db,
    view: ClassViewKey<'db>,
    platform: TargetPlatform,
}

impl<'db> Lookup<'db> {
    /// The name of the method `member` is, in the declaration the view reads;
    /// a local or anonymous class's methods are in its lowering-time record.
    fn method_name(&self, member: MemberId<'db>) -> Option<String> {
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
    fn binary_name(&self, tid: TypeId<'db>) -> String {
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
pub(crate) fn declared_below<'db>(
    db: &'db dyn Db,
    file: SourceFile,
    class: TypeId<'db>,
    owner: &str,
    name: &str,
) -> bool {
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let lookup = Lookup {
        db,
        view,
        platform: view.target_platform(db),
    };
    let name = vlie_item_tree::Name::new(name);
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut stack = vec![class];
    while let Some(next) = stack.pop() {
        if !seen.insert(next) || lookup.binary_name(next) == owner {
            continue;
        }
        let declares = vlie_declaration_index::type_decl_in(db, view, next)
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
        stack.extend(vlie_inference_bodies::direct_supertypes(db, view, next));
    }
    false
}

/// Whether a Java construct that needs `since` is in range for `file` under
/// its target versions.
pub(crate) fn available(db: &dyn Db, file: SourceFile, since: Availability) -> bool {
    since.permits(file.language(db), &TargetRelease::of_file(db, file))
}

/// The entry of `table` that the call resolved to `def` matches, for a call
/// in `file` under its target versions.
pub(crate) fn find_resolved<'db, 't>(
    db: &'db dyn Db,
    file: SourceFile,
    table: &'t [JdkMethod],
    def: &DefId<'db>,
) -> Option<&'t JdkMethod> {
    let (DefKind::Function(member) | DefKind::Constructor(member)) = def.kind else {
        return None;
    };
    let view = ClassViewKey::of_file(db, file.file_id(db));
    let lookup = Lookup {
        db,
        view,
        platform: view.target_platform(db),
    };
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

#[cfg(test)]
mod tests {
    use vlie_core::TargetVersions;
    use vlie_salsa::{LanguageVersions, TestDb};

    use super::*;

    const fn entry(
        owner: &'static str,
        name: &'static str,
        params: &'static [&'static str],
    ) -> JdkMethod {
        JdkMethod {
            owner,
            name,
            params,
            since: Availability::ALWAYS,
            receiver: Receiver::Exact,
        }
    }

    const STRING_IS_EMPTY: JdkMethod = entry("java.lang.String", "isEmpty", &[]);
    const COLLECTION_IS_EMPTY: JdkMethod = JdkMethod {
        receiver: Receiver::AnySubtype,
        ..entry("java.util.Collection", "isEmpty", &[])
    };
    const COLLECTION_ADD: JdkMethod = JdkMethod {
        receiver: Receiver::AnySubtype,
        ..entry("java.util.Collection", "add", &["java.lang.Object"])
    };
    const STRING_IS_BLANK: JdkMethod = JdkMethod {
        since: Availability::java(11),
        ..entry("java.lang.String", "isBlank", &[])
    };
    const STRING_INDEX_OF: JdkMethod = entry("java.lang.String", "indexOf", &["int", "int"]);
    const STRING_FROM_CHARS: JdkMethod = entry("java.lang.String", "copyValueOf", &["char[]"]);

    const JAVA: &str = "\
// ===== file: java/lang/Object.java =====
package java.lang;
public class Object {}
// ===== file: java/lang/String.java =====
package java.lang;
public final class String {
    public boolean isEmpty() { return true; }
    public boolean isBlank() { return true; }
    public int indexOf(int ch, int from) { return 0; }
    public static String copyValueOf(char[] data) { return null; }
}
// ===== file: java/util/Collection.java =====
package java.util;
public interface Collection<E> { boolean isEmpty(); boolean add(E e); }
// ===== file: java/util/ArrayList.java =====
package java.util;
public class ArrayList<E> implements Collection<E> {
    public boolean isEmpty() { return true; }
    public boolean add(E e) { return true; }
}
// ===== file: p/String.java =====
package p;
public final class String { public boolean isEmpty() { return true; } }
// ===== file: p/MyList.java =====
package p;
public class MyList extends java.util.ArrayList<java.lang.String> {
    public boolean isEmpty() { return false; }
}
// ===== file: p/Names.java =====
package p;
public class Names implements java.util.Collection<java.lang.String> {
    public boolean isEmpty() { return true; }
    public boolean add(java.lang.String s) { return true; }
}
// ===== file: p/Use.java =====
package p;
class Use {
    void run(java.lang.String s, p.String own, MyList mine, Names names,
             java.util.ArrayList<java.lang.String> list, char[] chars) {
        s.isEmpty();
        s.isBlank();
        s.indexOf(1, 2);
        java.lang.String.copyValueOf(chars);
        own.isEmpty();
        mine.isEmpty();
        list.isEmpty();
        names.add(\"x\");
        new java.util.Collection<java.lang.String>() {
            public boolean isEmpty() { return true; }
            public boolean add(java.lang.String s) { return true; }
        }.isEmpty();
    }
}
";

    /// The language versions of `java` and a Kotlin language version.
    fn set_versions(db: &mut TestDb, java: u8) {
        let versions = TargetVersions {
            java: JavaVersion(java),
            ..TargetVersions::default()
        };
        let lv = LanguageVersions::new(db.db(), std::collections::BTreeMap::new(), versions);
        db.db_mut().set_language_versions(lv);
    }

    fn load(source: &str, language: Language, java: u8) -> (TestDb, SourceFile) {
        let mut db = TestDb::new();
        let files = db.load_fixture(source, language);
        set_versions(&mut db, java);
        db.seal_workspace();
        let last = files.last().copied().expect("a fixture file");
        (db, last)
    }

    /// Whether `table` matches the call of `receiver.name` in `file`, found
    /// by the binary name of the method's declaring class and its name.
    fn matched(
        db: &TestDb,
        file: SourceFile,
        table: &[JdkMethod],
        owner: &str,
        name: &str,
    ) -> bool {
        let db = db.db();
        let mut found = Vec::new();
        let mut seen = Vec::new();
        for func in vlie_hir_queries::file_functions(db, file) {
            let inference = vlie_inference_bodies::inference(db, func);
            for def in inference.call_resolutions.values() {
                let DefKind::Function(member) = def.kind else {
                    continue;
                };
                let view = ClassViewKey::of_file(db, file.file_id(db));
                let lookup = Lookup {
                    db,
                    view,
                    platform: view.target_platform(db),
                };
                seen.push((lookup.method_name(member), lookup.binary_name(member.owner)));
                if lookup.method_name(member).as_deref() == Some(name)
                    && lookup.binary_name(member.owner) == owner
                {
                    found.push(find_resolved(db, file, table, def).is_some());
                }
            }
        }
        assert!(
            !found.is_empty(),
            "no resolved call of {owner}.{name}: {:?}",
            seen
        );
        found.iter().all(|m| *m)
    }

    #[test]
    fn resolved_string_is_empty_matches_and_a_user_string_does_not() {
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(
            &db,
            file,
            &[STRING_IS_EMPTY],
            "java.lang.String",
            "isEmpty"
        ));
        assert!(!matched(
            &db,
            file,
            &[STRING_IS_EMPTY],
            "p.String",
            "isEmpty"
        ));
    }

    #[test]
    fn primitive_and_array_parameters_match_their_java_spelling() {
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(
            &db,
            file,
            &[STRING_INDEX_OF],
            "java.lang.String",
            "indexOf"
        ));
        assert!(matched(
            &db,
            file,
            &[STRING_FROM_CHARS],
            "java.lang.String",
            "copyValueOf"
        ));
        let wrong = entry("java.lang.String", "indexOf", &["Int", "Int"]);
        assert!(!matched(&db, file, &[wrong], "java.lang.String", "indexOf"));
    }

    #[test]
    fn an_override_matches_only_when_subtypes_are_allowed() {
        let (db, file) = load(JAVA, Language::Java, 17);
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_IS_EMPTY
        };
        assert!(matched(
            &db,
            file,
            &[COLLECTION_IS_EMPTY],
            "p.MyList",
            "isEmpty"
        ));
        assert!(!matched(&db, file, &[exact], "p.MyList", "isEmpty"));
        assert!(matched(
            &db,
            file,
            &[COLLECTION_IS_EMPTY],
            "java.util.ArrayList",
            "isEmpty"
        ));
    }

    #[test]
    fn an_override_with_a_generic_parameter_matches_the_erased_entry() {
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(&db, file, &[COLLECTION_ADD], "p.Names", "add"));
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_ADD
        };
        assert!(!matched(&db, file, &[exact], "p.Names", "add"));
        let other = JdkMethod {
            params: &["java.lang.String"],
            ..COLLECTION_ADD
        };
        assert!(!matched(&db, file, &[other], "p.Names", "add"));
    }

    #[test]
    fn an_anonymous_class_override_matches_when_subtypes_are_allowed() {
        // An anonymous class has no binary name of its own: its owner is `""`.
        let (db, file) = load(JAVA, Language::Java, 17);
        assert!(matched(&db, file, &[COLLECTION_IS_EMPTY], "", "isEmpty"));
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_IS_EMPTY
        };
        assert!(!matched(&db, file, &[exact], "", "isEmpty"));
    }

    #[test]
    fn an_entry_with_a_release_matches_only_from_that_release() {
        let (below, file) = load(JAVA, Language::Java, 10);
        assert!(!matched(
            &below,
            file,
            &[STRING_IS_BLANK],
            "java.lang.String",
            "isBlank"
        ));
        let (at, file) = load(JAVA, Language::Java, 11);
        assert!(matched(
            &at,
            file,
            &[STRING_IS_BLANK],
            "java.lang.String",
            "isBlank"
        ));
    }

    #[test]
    fn a_kotlin_call_matches_a_plain_jdk_class_and_a_mapped_type() {
        const KOTLIN: &str = "\
// ===== file: java/lang/String.java =====
package java.lang;
public final class String { public boolean isEmpty() { return true; } }
// ===== file: java/util/Collection.java =====
package java.util;
public interface Collection<E> { boolean isEmpty(); }
// ===== file: kotlin/collections/Collections.kt =====
package kotlin.collections
interface Collection<out E> { fun isEmpty(): Boolean }
interface MutableCollection<E> : Collection<E> { fun add(e: E): Boolean }
interface MutableList<E> : MutableCollection<E>
// ===== file: use.kt =====
package p
fun run(s: java.lang.String, l: kotlin.collections.MutableList<kotlin.String>) {
    s.isEmpty()
    l.isEmpty()
    l.add(null)
}
";
        let (db, file) = load(KOTLIN, Language::Kotlin, 17);
        let table = [STRING_IS_EMPTY, COLLECTION_IS_EMPTY];
        assert!(matched(&db, file, &table, "java.lang.String", "isEmpty"));
        assert!(matched(
            &db,
            file,
            &table,
            "java.util.Collection",
            "isEmpty"
        ));
    }

    #[test]
    fn the_kotlin_gate_reads_the_api_version_not_the_language_version() {
        use std::collections::BTreeMap;
        use std::sync::Arc;
        use vlie_salsa::{Compilation, CompilationId, FileCompilations, KotlincOptions};

        let gated = Availability {
            java: None,
            kotlin: Some(KotlinVersion::V2_1),
        };
        let mut db = TestDb::new();
        let (sf, id) = db.add_kotlin("fun f() {}\n");
        let versions = LanguageVersions::new(
            db.db(),
            BTreeMap::new(),
            TargetVersions {
                kotlin: KotlinVersion::V2_2,
                ..TargetVersions::default()
            },
        );
        db.db_mut().set_language_versions(versions);
        let comp_id = CompilationId {
            module: "app".into(),
            name: "main".into(),
        };
        let by_file = BTreeMap::from([(id, comp_id.clone())]);
        let comps = BTreeMap::from([(
            comp_id.clone(),
            Compilation {
                kotlinc: Some(Arc::new(KotlincOptions::parse(&[
                    "-api-version=2.0".to_string()
                ]))),
                ..Compilation::default()
            },
        )]);
        let table = FileCompilations::new(db.db(), by_file.clone(), comps);
        db.db_mut().set_file_compilations(table);
        db.seal_workspace();

        let old_api = TargetRelease::of_file(db.db(), sf);
        assert!(!gated.permits(Language::Kotlin, &old_api));
        assert!(gated.permits(Language::Java, &old_api));

        let unset_table = FileCompilations::new(
            db.db(),
            by_file,
            BTreeMap::from([(comp_id, Compilation::default())]),
        );
        db.db_mut().set_file_compilations(unset_table);
        let unset = TargetRelease::of_file(db.db(), sf);
        assert!(gated.permits(Language::Kotlin, &unset));
    }

    #[test]
    fn declared_below_detects_anonymous_class_override() {
        let (mut db, file) = TestDb::single_java(
            "package p;\n\
             class Base { public int size() { return 0; } }\n\
             class Use { Base make() { return new Base() { public int size() { return 1; } }; } }\n",
        );
        db.seal_workspace();
        let db_ref = db.db();
        let anon_tid = vlie_hir_queries::file_functions(db_ref, file)
            .into_iter()
            .find_map(|func| {
                let infer = vlie_inference_bodies::inference(db_ref, func);
                infer
                    .expr_types
                    .values()
                    .find_map(|ty| match ty.kind(db_ref) {
                        vlie_type_model::TypeKind::Applied { base, .. }
                            if matches!(
                                base.origin(db_ref),
                                vlie_salsa::DeclOrigin::Anonymous { .. }
                            ) =>
                        {
                            Some(*base)
                        }
                        _ => None,
                    })
            })
            .expect("anonymous subclass TypeId");
        assert!(declared_below(db_ref, file, anon_tid, "p.Base", "size"));
    }
}
