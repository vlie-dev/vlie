// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! What the parsers make of several faults in one file (REQ-7601): each is
//! reported once and where it stands, and the declaration after it is read as
//! itself. javac and kotlinc reject each part below for the same missing
//! operand, type or body.

use proptest::prelude::*;
use vlie_parse_queries::DiagnosticKind::{self, *};
use vlie_parse_queries::{AstNode, Diagnostic, ParseMode, SyntaxNode, parse_java, parse_kotlin};
use vlie_syntax_kind::SyntaxKind;

type Fault = (&'static str, DiagnosticKind);

const JAVA_STATEMENTS: &[Fault] = &[
    ("for (int i : ) { }", JExpectedExpr),
    ("for (i = 0, ; ; ) { }", JExpectedExpr),
    ("for (, i = 0; ; ) { }", JExpectedExpr),
    ("for (; ; i++, ) { }", JExpectedExpr),
    ("for (; ; , i++) { }", JExpectedExpr),
    ("for (int i = ; ; ) { }", JExpectedExpr),
    ("for (int i = 0, j = ; ; ) { }", JExpectedExpr),
    ("for (; i < ; ) { }", JExpectedExpr),
    ("for (; ) { }", JExpectedExpr),
    ("if () { }", JExpectedExpr),
    ("while () { }", JExpectedExpr),
    ("do { } while ();", JExpectedExpr),
    ("switch () { }", JExpectedExpr),
    ("synchronized () { }", JExpectedExpr),
    ("throw ;", JExpectedExpr),
    ("assert ;", JExpectedExpr),
    ("assert a : ;", JExpectedExpr),
    ("f(a, );", JExpectedExpr),
    ("f(, a);", JExpectedExpr),
    ("a[b + ] = 1;", JExpectedExpr),
    ("a = ;", JExpectedExpr),
    ("a + = 1;", JUnexpectedInExpression),
    ("a ? : b;", JExpectedExpr),
    ("a ? b : ;", JExpectedExpr),
    ("r = () -> ;", JExpectedExpr),
    ("r = a -> ;", JExpectedExpr),
    ("try (A a = ) { }", JExpectedExpr),
    ("int a = ;", JExpectedExpr),
    ("int[] a = { 1, , 2 };", JExpectedExpr),
    ("new A<List<>>();", JExpectedType),
    ("new A<B, List<>>();", JExpectedType),
    ("new A<? extends B<>>();", JExpectedType),
    ("new A<>.B();", JExpectedType),
    ("A<> a;", JExpectedType),
    ("A<B, > a;", JExpectedType),
    ("A<? super > a;", JExpectedType),
    ("o = (A & ) a;", JExpectedType),
    ("@A(a = ) int a;", JExpectedExpr),
    ("switch (a) { case ; }", JExpectedExpr),
];

const JAVA_MEMBERS: &[Fault] = &[
    ("int a = ;", JExpectedExpr),
    ("A<> a;", JExpectedType),
    ("A<B<>> a;", JExpectedType),
    ("void f() throws { }", JExpectedType),
    ("<T extends > void f() { }", JExpectedType),
    ("<T, > void f() { }", JExpectedIdent),
    ("class B extends { }", JExpectedExtendsImplements),
    ("class B implements { }", JExpectedExtendsImplements),
    ("class B implements C, { }", JExpectedExtendsImplements),
    ("class B<T extends > { }", JExpectedType),
    ("interface I { static void f(); }", JIllegalMethodBody),
    ("interface I { default void f(); }", JIllegalMethodBody),
    ("interface I { private void f(); }", JIllegalMethodBody),
    ("@A(b = ) int a;", JExpectedExpr),
    ("@A({ 1, + }) int a;", JExpectedExpr),
    ("void f(int a, ) { }", JUnexpectedInParameterList),
    ("int f() { return a + ; }", JExpectedExpr),
];

/// Kotlin constructs whose body is missing before the declaration after them.
const KOTLIN_BODIES: &[Fault] = &[
    ("for (i in x)", KUnexpectedInForBody),
    ("while (x)", KUnexpectedInWhileBody),
    ("if (x)", KUnexpectedInIfBody),
    ("if (x) 1 else", KUnexpectedInIfBody),
];

/// Kotlin constructs that miss an operand or a type before the declaration
/// after them.
const KOTLIN_OPERANDS: &[Fault] = &[
    ("do ; ", KExpectedWhileKeyword),
    ("val a: = 1", KExpectedType),
    ("val a: List<Int", KExpectedGt),
    ("val a: suspend = 1", KExpectedType),
    ("val a: Int & = 1", KUnexpectedInDefinitelyNonNullType),
    ("fun .g() {}", KExpectedType),
    ("val a = -", KUnexpectedInExpression),
    ("val a =", KUnexpectedInExpression),
    ("return b@", KUnexpectedInPrimaryExpression),
];

/// The declarations that may follow a fault, `N` being its number.
const KOTLIN_NEXT: &[(&str, SyntaxKind)] = &[
    ("val zN = 1", SyntaxKind::KT_PROPERTY_DECL),
    ("fun zN() {}", SyntaxKind::KT_FUN_DECL),
    ("object ZN {}", SyntaxKind::KT_OBJECT_DECL),
    ("class ZN", SyntaxKind::KT_CLASS_DECL),
];

/// Declarations that start with a word or an annotation an operand can start
/// with too, so only a missing body shows them.
const KOTLIN_NEXT_MODIFIED: &[(&str, SyntaxKind)] = &[
    ("@A fun zN() {}", SyntaxKind::KT_FUN_DECL),
    ("suspend fun zN() {}", SyntaxKind::KT_FUN_DECL),
    ("data class ZN(val a: Int)", SyntaxKind::KT_CLASS_DECL),
];

/// A source under construction, with the range of each fault in it.
#[derive(Clone, Debug, Default)]
struct Faults {
    source: String,
    faults: Vec<(std::ops::Range<usize>, Fault)>,
    kept: Vec<(String, SyntaxKind)>,
}

impl Faults {
    fn push(&mut self, fault: Fault, next: (&str, SyntaxKind)) {
        let start = self.source.len();
        self.source.push_str(fault.0);
        // A missing token is reported at the one that stands in its place,
        // the first of the declaration after the fault.
        self.faults.push((start..self.source.len() + 2, fault));
        let next = (next.0.replace('N', &self.faults.len().to_string()), next.1);
        self.source.push('\n');
        self.source.push_str(&next.0);
        self.source.push('\n');
        self.kept.push(next);
    }

    fn check(&self, root: &SyntaxNode, errors: &[Diagnostic]) {
        let source = &self.source;
        assert_eq!(root.text().to_string(), *source);
        for (range, (part, kind)) in &self.faults {
            let kinds: Vec<_> = errors
                .iter()
                .filter(|error| range.contains(&usize::from(error.range.start())))
                .map(|error| error.kind)
                .collect();
            assert_eq!(kinds, [*kind], "`{part}` in:\n{source}");
        }
        assert_eq!(errors.len(), self.faults.len(), "{errors:?} in:\n{source}");
        for (text, kind) in &self.kept {
            assert!(
                root.descendants()
                    .any(|n| n.kind() == *kind && n.text().to_string().trim() == text),
                "`{text}` isn't kept in:\n{source}"
            );
        }
    }

    fn check_java(&self) {
        let parse = parse_java(&self.source, ParseMode::Full);
        self.check(parse.tree().syntax(), parse.errors());
    }

    fn check_kotlin(&self) {
        let parse = parse_kotlin(&self.source, ParseMode::Full);
        self.check(parse.tree().syntax(), parse.errors());
    }
}

fn java(members: &[Fault], statements: &[Fault]) -> Faults {
    let mut faults = Faults::default();
    faults.source.push_str("class Z {\n");
    for member in members {
        faults.push(*member, ("int kN;", SyntaxKind::FIELD_DECL));
    }
    faults.source.push_str("void m() {\n");
    for statement in statements {
        faults.push(*statement, ("int kN;", SyntaxKind::LOCAL_VAR_DECL));
    }
    faults.source.push_str("}\nint last;\n}\n");
    faults
        .kept
        .push(("int last;".to_owned(), SyntaxKind::FIELD_DECL));
    faults
}

fn kotlin(parts: &[(Fault, (&'static str, SyntaxKind))]) -> Faults {
    let mut faults = Faults::default();
    faults.source.push_str("fun f() {\n");
    for (fault, next) in parts {
        faults.push(*fault, *next);
    }
    faults.source.push_str("}\nval last = 1\n");
    faults
        .kept
        .push(("val last = 1".to_owned(), SyntaxKind::KT_PROPERTY_DECL));
    faults
}

#[test]
fn java_each_fault_is_reported_once_and_keeps_what_follows() {
    for member in JAVA_MEMBERS {
        java(&[*member], &[]).check_java();
    }
    for statement in JAVA_STATEMENTS {
        java(&[], &[*statement]).check_java();
    }
}

#[test]
fn kotlin_each_fault_is_reported_once_and_keeps_what_follows() {
    for next in KOTLIN_NEXT {
        for fault in KOTLIN_BODIES.iter().chain(KOTLIN_OPERANDS) {
            kotlin(&[(*fault, *next)]).check_kotlin();
        }
    }
    for next in KOTLIN_NEXT_MODIFIED {
        for fault in KOTLIN_BODIES {
            kotlin(&[(*fault, *next)]).check_kotlin();
        }
    }
}

#[test]
fn kotlin_stalled_angle_list_entry_keeps_the_following_declaration() {
    for source in [
        "class Broken<*>\nval after = 1\n",
        "val broken: List<in> = TODO()\nval after = 1\n",
    ] {
        let parse = parse_kotlin(source, ParseMode::Full);
        let root = parse.tree().syntax().clone();
        assert_eq!(root.text().to_string(), source);
        assert_eq!(parse.errors().len(), 1, "{source}: {:?}", parse.errors());
        assert!(root.descendants().any(|node| {
            node.kind() == SyntaxKind::KT_PROPERTY_DECL
                && node.text().to_string().trim() == "val after = 1"
        }));
    }
}

fn some(faults: &'static [Fault]) -> impl Strategy<Value = Vec<Fault>> {
    prop::collection::vec(prop::sample::select(faults), 0..8)
}

proptest! {
    #[test]
    fn java_no_fault_hides_another(
        members in some(JAVA_MEMBERS),
        statements in some(JAVA_STATEMENTS),
    ) {
        java(&members, &statements).check_java();
    }

    #[test]
    fn kotlin_no_fault_hides_another(
        parts in prop::collection::vec(
            prop_oneof![
                (prop::sample::select(KOTLIN_OPERANDS), prop::sample::select(KOTLIN_NEXT)),
                (prop::sample::select(KOTLIN_BODIES), prop::sample::select(KOTLIN_NEXT)),
                (prop::sample::select(KOTLIN_BODIES), prop::sample::select(KOTLIN_NEXT_MODIFIED)),
            ],
            0..8,
        ),
    ) {
        kotlin(&parts).check_kotlin();
    }
}
