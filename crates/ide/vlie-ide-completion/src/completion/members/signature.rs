// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! The signature member completion tells a method's overloads apart by
//! (JLS 8.4.2): two methods of one name are one member when one redeclares
//! the other.

use vlie_item_tree::{Name, TypeRef};
use vlie_salsa::{Db, DeclOrigin, TypeId};
use vlie_type_model::{Type, TypeKind};

use crate::render::type_ref_text;

/// What makes a method the one a subtype redeclares (JLS 8.4.2).
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) struct Signature<'db> {
    /// The parameter types read as members of the receiver's class, a
    /// supertype's type variables replaced by the arguments the class gives
    /// them; `None` when a parameter type doesn't resolve, as a JDK type
    /// does not without a JDK on the classpath.
    pub(super) resolved: Option<Box<[Type<'db>]>>,
    /// The parameter types as written, for when either method's don't
    /// resolve.
    pub(super) written: Box<[WrittenParam]>,
}

/// One parameter type as written: its text with its type arguments erased,
/// or a type variable of the method or of the class declaring it, whose
/// argument in the receiver's class written types can't tell.
#[derive(Clone, Debug, PartialEq, Eq)]
pub(super) enum WrittenParam {
    Type(String),
    Variable,
}

impl<'db> Signature<'db> {
    /// Whether a method with this signature and one with `other`, both
    /// members of one class, are one member: an override of the other. The
    /// resolved types decide when both methods have them; otherwise the
    /// written ones do, a type variable standing for any type.
    pub(super) fn redeclares(&self, other: &Self, db: &'db dyn Db) -> bool {
        if let (Some(mine), Some(theirs)) = (&self.resolved, &other.resolved) {
            return mine.len() == theirs.len()
                && mine
                    .iter()
                    .zip(theirs.iter())
                    .all(|(&a, &b)| same_parameter_type(db, a, b));
        }
        self.written.len() == other.written.len()
            && self
                .written
                .iter()
                .zip(other.written.iter())
                .all(|(a, b)| match (a, b) {
                    (WrittenParam::Variable, _) | (_, WrittenParam::Variable) => true,
                    (WrittenParam::Type(a), WrittenParam::Type(b)) => a == b,
                })
    }
}

impl WrittenParam {
    /// `ty` as written, a type variable when it is one of `variables` or
    /// written as one.
    pub(super) fn of(ty: &TypeRef, variables: &[Name], kotlin: bool) -> Self {
        match ty.unannotated() {
            TypeRef::TypeVariable { .. } => Self::Variable,
            TypeRef::Named {
                qualifier,
                name,
                type_args,
                ..
            } if qualifier.is_empty() && type_args.is_empty() && variables.contains(name) => {
                Self::Variable
            }
            _ => Self::Type(erased(&type_ref_text(ty, kotlin)).replace(['!', '?'], "")),
        }
    }
}

/// Whether two parameter types, read as members of one class, are the same
/// type: equal apart from nullability, which no JVM signature tells apart,
/// or each the type variable a method declares at the same position, which
/// the methods' own type parameters adapt to each other (JLS 8.4.4).
fn same_parameter_type<'db>(db: &'db dyn Db, a: Type<'db>, b: Type<'db>) -> bool {
    if a.with_nullability_stripped(db) == b.with_nullability_stripped(db) {
        return true;
    }
    match (a.kind(db), b.kind(db)) {
        (
            TypeKind::TypeParam {
                owner: a_owner,
                index: a_index,
            },
            TypeKind::TypeParam {
                owner: b_owner,
                index: b_index,
            },
        ) => {
            a_index == b_index
                && declared_by_method(db, *a_owner)
                && declared_by_method(db, *b_owner)
        }
        _ => false,
    }
}

/// Whether `owner`, the owner of a type variable, is a method rather than
/// a class: a class is a source, library, local or anonymous type.
fn declared_by_method(db: &dyn Db, owner: TypeId<'_>) -> bool {
    !matches!(
        owner.origin(db),
        DeclOrigin::Source(_)
            | DeclOrigin::Bytecode
            | DeclOrigin::Local { .. }
            | DeclOrigin::Anonymous { .. }
    )
}

/// `text` without its type arguments: `Map<K, List<V>>[]` is `Map[]`.
fn erased(text: &str) -> String {
    let mut depth = 0usize;
    text.chars()
        .filter(|&c| match c {
            '<' => {
                depth += 1;
                false
            }
            '>' => {
                depth = depth.saturating_sub(1);
                false
            }
            _ => depth == 0,
        })
        .collect()
}

#[cfg(test)]
mod tests {
    use rowan::TextSize;
    use vlie_salsa::TestDb;

    use crate::completion::tests::labels;
    use crate::completion::{CompletionItem, Completions, completion};

    #[test]
    fn unresolved_kotlin_override_matches_java_platform_parameter() {
        let mut db = TestDb::new();
        db.add_java("package p; public class Base<E> { public void put(String s) {} }");
        let text = "import p.Base\nclass Sub : Base<Int>() { override fun put(s: String) {} fun f() { this. } }";
        let file = db.add_kotlin(text).0;
        db.seal_workspace();
        let offset = TextSize::from((text.find("this.").unwrap() + 5) as u32);
        let found = completion(db.db(), file, offset);
        assert_eq!(named(&found, "put").len(), 1, "{:?}", labels(&found));
    }

    /// The items of `found` labeled `label`.
    fn named<'a>(found: &'a Completions, label: &str) -> Vec<&'a CompletionItem> {
        found.items.iter().filter(|i| i.label == label).collect()
    }

    /// The details of the items of `found` labeled `label`, sorted.
    fn details(found: &Completions, label: &str) -> Vec<String> {
        let mut details: Vec<String> = named(found, label)
            .iter()
            .filter_map(|i| i.detail.clone())
            .collect();
        details.sort();
        details
    }

    /// The completions after the `this.` that follows `anchor` in `text`.
    fn after_this(
        db: &TestDb,
        file: vlie_salsa::SourceFile,
        text: &str,
        anchor: &str,
    ) -> Completions {
        let base = text.find(anchor).unwrap();
        let dot = base + text[base..].find("this.").unwrap() + "this.".len();
        completion(db.db(), file, TextSize::from(dot as u32))
    }

    /// REQ-8773: `this.` offers each overload of a name, told apart by
    /// parameter types, and an override once, in a declared, a local and an
    /// anonymous class.
    #[test]
    fn overloads_differ_by_parameter_types_and_an_override_appears_once() {
        let text = "\
interface Source<T> { void accept(T item); }
class Base {
    void put(int a) {}
    void same(int a) {}
}
class Sub extends Base implements Source<String> {
    void put(long a) {}
    @Override void same(int a) {}
    public void accept(String item) {}
    void declared() {
        this.
    }
    void inner() {
        class Local {
            void put(int a) {}
            void put(long a) {}
            void same(int a) {}
            void inLocal() {
                this.
            }
        }
        Base anonymous = new Base() {
            void put(long a) {}
            void same(int a) {}
            void inAnonymous() {
                this.
            }
        };
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();

        let declared = after_this(&db, file, text, "void declared()");
        assert_eq!(
            details(&declared, "put"),
            ["(int a)", "(long a)"],
            "declared put: {:?}",
            labels(&declared)
        );
        assert_eq!(named(&declared, "same").len(), 1, "declared same");
        assert_eq!(named(&declared, "accept").len(), 1, "declared accept");

        let local = after_this(&db, file, text, "void inLocal()");
        assert_eq!(
            details(&local, "put"),
            ["(int a)", "(long a)"],
            "local put: {:?}",
            labels(&local)
        );
        assert_eq!(named(&local, "same").len(), 1, "local same");

        let anonymous = after_this(&db, file, text, "void inAnonymous()");
        assert_eq!(
            details(&anonymous, "put"),
            ["(int a)", "(long a)"],
            "anonymous put: {:?}",
            labels(&anonymous)
        );
        assert_eq!(named(&anonymous, "same").len(), 1, "anonymous same");
    }

    /// REQ-8773: a type variable parameter stands for the argument the
    /// subclass gives it, so `put(T)` inherited by `B<S, N> extends A<S>` is
    /// `put(S)`, another overload than `B`'s own `put(N)`, while `C<S>
    /// extends A<S>`'s `put(S)` overrides it and appears once.
    #[test]
    fn an_inherited_type_variable_parameter_is_compared_after_substitution() {
        let text = "\
class A<T> { void put(T t) {} }
class B<S, N> extends A<S> {
    void put(N n) {}
    void inB() {
        this.
    }
}
class C<S> extends A<S> {
    void put(S s) {}
    void inC() {
        this.
    }
}
";
        let mut db = TestDb::new();
        let file = db.add_java(text).0;
        db.seal_workspace();

        let overload = after_this(&db, file, text, "void inB()");
        assert_eq!(
            details(&overload, "put"),
            ["(N n)", "(T t)"],
            "B put: {:?}",
            labels(&overload)
        );
        let overriding = after_this(&db, file, text, "void inC()");
        assert_eq!(
            details(&overriding, "put"),
            ["(S s)"],
            "C put: {:?}",
            labels(&overriding)
        );
    }
}
