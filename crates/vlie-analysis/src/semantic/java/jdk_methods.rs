// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The JDK method table: library-call checks name the JDK method they match
//! by its resolved identity, never by a spelled type name.
//!
//! An entry names the owner's binary name, the method name, the erasures of
//! its parameter types, the release that gates it and the receiver rule. A
//! call matches when the callee `vlie-infer` resolved has that name and those
//! erasures and its declaring class is the entry's owner, or, when the rule
//! allows subtypes, a subtype of it. A user class named `String` has another
//! binary name and never matches, however the call spells the type.
//!
//! The table holds identity and release only. Whether a JDK method is free
//! of side effects, and the role a collection method plays, belong to the
//! domain tables that need them.

use rustc_hash::FxHashSet;
use vlie_common::{JavaVersion, KotlinVersion, Language, TargetVersions};
use vlie_hir::{DefId, DefKind};
use vlie_salsa::{Db, TypeId};

/// What the declaring class of a matched callee may be.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
pub enum Receiver {
    /// The entry's owner itself: an override in a subtype is another method.
    Exact,
    /// The entry's owner or any subtype, so an override in user code matches.
    AnySubtype,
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

    /// Whether a call written in `language` is in range under `versions`.
    pub fn permits(&self, language: Language, versions: &TargetVersions) -> bool {
        match language {
            Language::Java => self.java.is_none_or(|since| versions.java >= since),
            Language::Kotlin | Language::KotlinScript => {
                self.kotlin.is_none_or(|since| versions.kotlin >= since)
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
    pub name: &'static str,
    /// The canonical names of the parameter types' erasures: `int`,
    /// `java.lang.CharSequence`, `java.lang.Object[]`.
    pub params: &'static [&'static str],
    /// The release that gates the replacement the check suggests.
    pub since: Availability,
    pub receiver: Receiver,
}

/// A resolved callee, read from the declaration `vlie-infer` resolved a
/// call to.
#[derive(Clone, Debug, PartialEq, Eq)]
pub struct Callee {
    /// The declaring class's binary name.
    pub owner: String,
    /// The binary names of the declaring class's supertypes, transitively.
    pub supertypes: FxHashSet<String>,
    pub name: String,
    pub params: Box<[String]>,
}

impl Callee {
    /// The callee a call resolved to `def`: `None` when `def` is no method,
    /// or the method's name or parameter types don't resolve.
    pub fn of<'db>(
        db: &'db dyn Db,
        view: vlie_def::ClassViewKey<'db>,
        def: &DefId<'db>,
    ) -> Option<Callee> {
        let DefKind::Function(member) = def.kind else {
            return None;
        };
        let name = vlie_def::type_decl(db, member.owner)
            .member(db, member.index)?
            .name
            .to_string();
        let params =
            vlie_infer::erased_parameter_names(db, view, member.owner, member.owner, member.index)?;
        Some(Callee {
            owner: binary_name(db, member.owner),
            supertypes: supertype_names(db, view, member.owner),
            name,
            params,
        })
    }
}

/// `tid`'s binary name, `java.util.Map$Entry`.
fn binary_name(db: &dyn Db, tid: TypeId<'_>) -> String {
    let fqn = tid.fqn(db);
    let classes = fqn.class_path.join("$");
    if fqn.package.is_empty() {
        classes
    } else {
        format!("{}.{classes}", fqn.package)
    }
}

/// The binary names of every proper supertype of `class`, found with a
/// worklist and a seen set, as a hierarchy may be cyclic in broken code.
fn supertype_names<'db>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    class: TypeId<'db>,
) -> FxHashSet<String> {
    let mut seen: FxHashSet<TypeId<'db>> = FxHashSet::default();
    let mut stack = vec![class];
    seen.insert(class);
    let mut names = FxHashSet::default();
    while let Some(next) = stack.pop() {
        for sup in vlie_infer::direct_supertypes(db, view, next) {
            if seen.insert(sup) {
                names.insert(binary_name(db, sup));
                stack.push(sup);
            }
        }
    }
    names
}

impl JdkMethod {
    /// Whether `callee` is this method for a call written in `language`
    /// under `versions`.
    pub fn matches(&self, callee: &Callee, language: Language, versions: &TargetVersions) -> bool {
        self.since.permits(language, versions)
            && callee.name == self.name
            && callee
                .params
                .iter()
                .map(String::as_str)
                .eq(self.params.iter().copied())
            && match self.receiver {
                Receiver::Exact => callee.owner == self.owner,
                Receiver::AnySubtype => {
                    callee.owner == self.owner || callee.supertypes.contains(self.owner)
                }
            }
    }
}

/// The entry of `table` that `callee` matches, for a call written in
/// `language` under `versions`.
pub fn find<'t>(
    table: &'t [JdkMethod],
    callee: &Callee,
    language: Language,
    versions: &TargetVersions,
) -> Option<&'t JdkMethod> {
    table
        .iter()
        .find(|entry| entry.matches(callee, language, versions))
}

/// The entry of `table` that the call resolved to `def` matches, under the
/// target versions of `file`.
pub fn find_resolved<'db, 't>(
    db: &'db dyn Db,
    view: vlie_def::ClassViewKey<'db>,
    file: vlie_common::FileId,
    language: Language,
    table: &'t [JdkMethod],
    def: &DefId<'db>,
) -> Option<&'t JdkMethod> {
    let callee = Callee::of(db, view, def)?;
    let versions = vlie_salsa::resolve_target_versions(db, file);
    find(table, &callee, language, &versions)
}

#[cfg(test)]
mod tests {
    use vlie_salsa::{SourceFile, TestDb};

    use super::*;

    const STRING_IS_EMPTY: JdkMethod = JdkMethod {
        owner: "java.lang.String",
        name: "isEmpty",
        params: &[],
        since: Availability::ALWAYS,
        receiver: Receiver::Exact,
    };
    const COLLECTION_IS_EMPTY: JdkMethod = JdkMethod {
        owner: "java.util.Collection",
        name: "isEmpty",
        params: &[],
        since: Availability::ALWAYS,
        receiver: Receiver::AnySubtype,
    };
    const STRING_IS_BLANK: JdkMethod = JdkMethod {
        owner: "java.lang.String",
        name: "isBlank",
        params: &[],
        since: Availability::java(11),
        receiver: Receiver::Exact,
    };

    const FIXTURE: &str = "\
// ===== file: java/lang/Object.java =====
package java.lang;
public class Object {}
// ===== file: java/lang/String.java =====
package java.lang;
public final class String {
    public boolean isEmpty() { return true; }
    public boolean isBlank() { return true; }
    public int indexOf(int ch, int from) { return 0; }
}
// ===== file: java/util/Collection.java =====
package java.util;
public interface Collection<E> { boolean isEmpty(); }
// ===== file: java/util/ArrayList.java =====
package java.util;
public class ArrayList<E> implements Collection<E> { public boolean isEmpty() { return true; } }
// ===== file: p/String.java =====
package p;
public final class String { public boolean isEmpty() { return true; } }
// ===== file: p/MyList.java =====
package p;
public class MyList extends java.util.ArrayList<java.lang.String> {
    public boolean isEmpty() { return false; }
}
// ===== file: p/Use.java =====
package p;
class Use {
    void run(java.lang.String s, p.String own, MyList mine, java.util.ArrayList<java.lang.String> list) {
        s.isEmpty();
        s.isBlank();
        own.isEmpty();
        mine.isEmpty();
        list.isEmpty();
    }
}
";

    fn versions(java: u8) -> TargetVersions {
        TargetVersions {
            java: JavaVersion(java),
            ..TargetVersions::default()
        }
    }

    /// The callees of the calls in `Use.run`, in source order.
    fn callees(db: &TestDb, file: SourceFile) -> Vec<Callee> {
        let db = db.db();
        let view = vlie_def::ClassViewKey::of_file(db, file.file_id(db));
        let mut out = Vec::new();
        for func in vlie_hir::file_functions(db, file) {
            let inference = vlie_infer::inference(db, func);
            let mut calls: Vec<_> = inference.call_resolutions.iter().collect();
            calls.sort_by_key(|(id, _)| format!("{id:?}"));
            out.extend(
                calls
                    .into_iter()
                    .filter_map(|(_, def)| Callee::of(db, view, def)),
            );
        }
        out
    }

    fn fixture() -> (TestDb, SourceFile) {
        let mut db = TestDb::new();
        let files = db.load_fixture(FIXTURE, Language::Java);
        db.seal_workspace();
        let last = files.last().copied().expect("Use.java");
        (db, last)
    }

    fn pick<'a>(callees: &'a [Callee], owner: &str, name: &str) -> &'a Callee {
        callees
            .iter()
            .find(|c| c.owner == owner && c.name == name)
            .unwrap_or_else(|| panic!("no resolved call of {owner}.{name}: {callees:?}"))
    }

    #[test]
    fn resolved_string_is_empty_matches_and_a_user_string_does_not() {
        let (db, file) = fixture();
        let callees = callees(&db, file);
        let table = [STRING_IS_EMPTY];
        let jdk = pick(&callees, "java.lang.String", "isEmpty");
        assert!(find(&table, jdk, Language::Java, &versions(17)).is_some());
        let own = pick(&callees, "p.String", "isEmpty");
        assert!(find(&table, own, Language::Java, &versions(17)).is_none());
    }

    #[test]
    fn an_override_in_user_code_matches_only_when_subtypes_are_allowed() {
        let (db, file) = fixture();
        let callees = callees(&db, file);
        let over = pick(&callees, "p.MyList", "isEmpty");
        let v = versions(17);
        assert!(find(&[COLLECTION_IS_EMPTY], over, Language::Java, &v).is_some());
        let exact = JdkMethod {
            receiver: Receiver::Exact,
            ..COLLECTION_IS_EMPTY
        };
        assert!(find(&[exact], over, Language::Java, &v).is_none());
        let list = pick(&callees, "java.util.ArrayList", "isEmpty");
        assert!(find(&[COLLECTION_IS_EMPTY], list, Language::Java, &v).is_some());
    }

    #[test]
    fn an_entry_with_a_release_matches_only_from_that_release() {
        let (db, file) = fixture();
        let callees = callees(&db, file);
        let blank = pick(&callees, "java.lang.String", "isBlank");
        let table = [STRING_IS_BLANK];
        assert!(find(&table, blank, Language::Java, &versions(10)).is_none());
        assert!(find(&table, blank, Language::Java, &versions(11)).is_some());
    }

    #[test]
    fn parameter_erasures_distinguish_overloads() {
        let (db, file) = fixture();
        let callees = callees(&db, file);
        let is_empty = pick(&callees, "java.lang.String", "isEmpty");
        let with_param = JdkMethod {
            params: &["int"],
            ..STRING_IS_EMPTY
        };
        assert!(find(&[with_param], is_empty, Language::Java, &versions(17)).is_none());
    }

    #[test]
    fn kotlin_calls_are_gated_by_the_kotlin_api_version() {
        let entry = JdkMethod {
            since: Availability {
                java: None,
                kotlin: Some(KotlinVersion { major: 1, minor: 5 }),
            },
            ..STRING_IS_EMPTY
        };
        let callee = Callee {
            owner: "java.lang.String".into(),
            supertypes: FxHashSet::default(),
            name: "isEmpty".into(),
            params: Box::new([]),
        };
        let at = |minor| TargetVersions {
            kotlin: KotlinVersion { major: 1, minor },
            ..TargetVersions::default()
        };
        assert!(find(&[entry], &callee, Language::Kotlin, &at(4)).is_none());
        assert!(find(&[entry], &callee, Language::Kotlin, &at(5)).is_some());
        assert!(find(&[entry], &callee, Language::Java, &at(4)).is_some());
    }
}
