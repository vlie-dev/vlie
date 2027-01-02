// SPDX-FileCopyrightText: 2027 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Generated Java files: compilation units, `package-info.java` and
//! `module-info.java`.

use proptest::prelude::*;
use vlie_core::Language;

use super::generate::{Grammar, Lexer};
use super::{check_parity, config};

/// `f`: file, `d`: type declaration, `m`: members, `k`: enum constants,
/// `b`: statements of a body, `e`: expression, `i`: variable initializer,
/// `v`: array elements, `t`: type, `n`: name, `p`: parameters, `a`: modifiers,
/// `c`: trivia.
pub(super) const UNIT: Grammar = Grammar {
    start: "%h%d\n%f",
    rules: &[
        (
            'h',
            &[
                "",
                "package p.q;\n",
                "@A(%e) package p;\nimport a.B;\n",
                "%cimport a.*;\nimport static a.B.c;\nimport module java.base;\n",
            ],
        ),
        (
            'f',
            &["", "%d\n%f", "%d\n%d\n", "void main() {%b}\n%f", "%c"],
        ),
        (
            'd',
            &[
                "class C {}",
                "%aclass %n {\n%m}",
                "%aclass %n<T extends %t> extends B<T> implements I, J<%t> {%m%m}",
                "%ainterface %n extends I<%t> {\n%q%m}",
                "%aenum %n implements I {\n%k;\n%m}",
                "enum %n { %k }",
                "%arecord %n(%p) implements I {\n%n {%b}\n%m}",
                "record %n<T>(%t %n, @A(%e) int... xs) {%m}",
                "%a@interface %n {\n%t %n() default %v;\nint[] x() default {%w};\n%m}",
                "sealed interface S permits A, B {%m}",
                "sealed interface S {} final class A implements S {%m}",
                "non-sealed class %n {%m}",
                "/** @deprecated */ class %n {%m}",
            ],
        ),
        ('m', &["", "%o\n%m", "%o\n%o\n", "%o", "%c%o\n"]),
        (
            'o',
            &[
                "int x;",
                "%avoid %n(%p) {%b}",
                "%a%t %n(%p) throws E {%b}\n",
                "%a%t %n = %i, %n[] = {%w}, %n;",
                "static final int X = %e;",
                "abstract %t %n(%p);",
                "%n(%p) {%b}",
                "{%b}",
                "static {%b}",
                "%d",
                "<T> T %n(%t %n) {%b}",
                "native void n();",
                "%a%t x;",
                ";",
                "default void %n() {%b}",
                "void r(C this, int x[]) {%b}",
            ],
        ),
        (
            'q',
            &[
                "",
                "void g();\n",
                "default int %n() {%b}\n",
                "private static void %n(%p) {%b}\n",
                "int X = %i;\n",
            ],
        ),
        (
            'k',
            &[
                "A",
                "A, B",
                "A(%e) {%m}, B {}",
                "/** @deprecated */ A, %k",
                "@A(%e) %n(() -> {%b})",
                "A,",
            ],
        ),
        ('b', &["", "%s", "%s%b", "%s%s%b", "\n%s\n%b"]),
        (
            's',
            &[
                " f();",
                "return %e;",
                "int x = %i;",
                "if (%e) {%b} else {%b}",
                "if (%e) %s else %s",
                "for (int i = 0; %e; i++) {%b}",
                "for (%t v : %e) %s",
                "while (%e) {%b}",
                "do {%b} while (%e);",
                "try (var r = %e) {%b} catch (A | B e) {%b} finally {%b}",
                "switch (%e) { case 1: %b break; default: %b }",
                "switch (%e) { case A a when %e -> {%b} default -> f(%e); }",
                "class L {%m}",
                "record R(%p) {%m}",
                "{%b}",
                "// }\n",
                "/* { */",
                "String s = \"}\" + '{' + \"\\\"{\";",
                "l: for (;;) { break l; }",
                "synchronized (%e) {%b}",
                "throw new E(%e);",
                "final var x = %e;",
                "assert %e : \"{\";",
                "yield %e;",
                "x = %e;",
                "%t[] a = {%w};",
                "if (%e instanceof P(var a, int b) && a) {%b}",
                "interface L {%m}",
                "@A(%e) int z;",
            ],
        ),
        (
            'e',
            &[
                "1",
                "x",
                "\"}\"",
                "'{'",
                "\"\"\"\n  { \\\" \"\n  \"\"\"",
                "f(%e, %e)",
                "%e + %e",
                "() -> {%b}",
                "x -> %e",
                "(int a, var b) -> {%b}",
                "new C(%e) {%m}",
                "new int[]{%w}",
                "new int[%e][]",
                "switch (%e) { case 1, 2 -> %e; default -> {%b} }",
                "(%t) %e",
                "%e.f",
                "a[%e]",
                "%e ? %e : %e",
                "C::new",
                "A.B.<%t>g(%e)",
                "x instanceof %t y",
                "(%e)",
                "!%e",
                "a < b",
                "\"\u{e9}\u{4e16}{\"",
                "\"\\u007b\"",
                "this",
                "int.class",
                "x = %e",
                "a >> 2",
                "switch (%e) { case A: yield %e; default: {%b} }",
            ],
        ),
        (
            'i',
            &[
                "1",
                "%e",
                "{%w}",
                "{{%w}, {%w}}",
                "{{{{{%w}}}}}",
                "() -> {%b}",
                "new C() {%m}",
            ],
        ),
        ('v', &["1", "%e", "{%w}", "@A(%e)"]),
        ('w', &["", "%e", "%e, %i", "{%w}", "%i, {%w},"]),
        (
            't',
            &[
                "int",
                "A",
                "A<%t>",
                "%t[]",
                "Map<%t, List<%t>>",
                "a.B<? super %t>",
                "@A(%e) String",
                "A<?>",
                "double",
                "var",
            ],
        ),
        (
            'n',
            &[
                "x", "A", "\u{e9}", "record", "sealed", "$_", "yield", "permits", "b1",
            ],
        ),
        (
            'p',
            &[
                "",
                "int x",
                "%t %n",
                "final %t %n, %t... xs",
                "@A(%e) %t %n[]",
                "A<%t> a, int b",
            ],
        ),
        (
            'a',
            &[
                "",
                "public ",
                "@A ",
                "private static ",
                "@A(%e) protected ",
                "final ",
                "@A(v = {%w}, b = %e) ",
                "@a.B() public static final ",
                "abstract ",
                "/** {@code } } */ ",
                "synchronized ",
            ],
        ),
        (
            'c',
            &[
                "",
                "// }\n",
                "/* { */",
                "/** @deprecated { */\n",
                "\n\n",
                "// \u{1f600}\n",
            ],
        ),
    ],
};

/// Text that ends, opens or joins constructs where it does not belong.
pub(super) const STRAYS: &[&str] = &[
    "{",
    "}",
    "(",
    ")",
    "[",
    "]",
    "<",
    ">",
    ";",
    ",",
    ".",
    "=",
    "\"",
    "'",
    "\"\"\"",
    "/*",
    "*/",
    "//",
    "\n",
    "@",
    "@A ",
    "->",
    "::",
    "...",
    "class ",
    "class X { ",
    "interface ",
    "enum ",
    "record ",
    "record R(",
    "@interface ",
    "public ",
    "private ",
    "static ",
    "static class ",
    "final ",
    "default ",
    "abstract ",
    "void f() {",
    "void ",
    "int ",
    "x ",
    "case ",
    "switch ",
    "new ",
    "return ",
    "if ",
    "else ",
    "try ",
    "catch ",
    "\\",
    "#",
    "\u{1f600}",
    "\u{1a}",
    "import ",
    "package ",
    "throws ",
    "extends ",
    "implements ",
    "permits ",
    "sealed ",
    "non-sealed ",
    "&",
    "+",
    "0x",
    "1",
    "?",
    ":",
    "this",
    "super",
    "}}",
    "{{",
    "int x = ",
    "int f(",
    "instanceof ",
    "\\u007d",
    "\\u007b",
];

const PACKAGE_INFO: Grammar = Grammar {
    start: "%c%a%c%f",
    rules: &[
        (
            'a',
            &[
                "package a.b;\n",
                "@A(%e) package a;\n",
                "@A @B(v = {%e, %e}) package a.b.c;\n",
            ],
        ),
        (
            'f',
            &[
                "",
                "import a.B;\n",
                "import static a.B.*;\nimport a.*;\n",
                "%cclass C { void f() { f(%e); } }\n",
            ],
        ),
        (
            'e',
            &[
                "1",
                "\"{\"",
                "@A(%e)",
                "{%e, %e}",
                "{}",
                "A.class",
                "-1 + %e",
                "\"a\" + \"b\"",
                "E.X",
            ],
        ),
        (
            'c',
            &["", "/** Docs {@code }}. */\n", "// {\n", "/* \u{e9} */"],
        ),
    ],
};

const MODULE_INFO: Grammar = Grammar {
    start: "%c%i%amodule %n {\n%r}%c",
    rules: &[
        ('i', &["", "import a.B;\n", "import a.*;\nimport b.C;\n"]),
        (
            'a',
            &[
                "",
                "@A ",
                "open ",
                "@A({1, 2}) open ",
                "@Deprecated(since = \"{\") ",
            ],
        ),
        ('r', &["", "%d\n%r", "%d%c%d\n%r", "%d%r"]),
        (
            'd',
            &[
                "requires a;",
                "requires static transitive %n;",
                "requires transitive;",
                "exports %n;",
                "exports %n to %n, %n;",
                "opens %n to %n;",
                "opens %n;",
                "uses %n;",
                "provides %n with %n, %n;",
            ],
        ),
        ('n', &["a", "a.b", "a.b.c", "\u{e9}.x", "open.to", "with"]),
        ('c', &["", "/** Docs. */\n", "// }\n", "/* { */"]),
    ],
};

fn check(path: &str, source: &str) -> Result<(), TestCaseError> {
    check_parity(path, source, Language::Java).map(drop)
}

proptest! {
    #![proptest_config(config())]

    #[test]
    fn composed_units_have_equal_item_trees(source in UNIT.sources()) {
        check("/src/C.java", &source)?;
    }

    #[test]
    fn damaged_units_have_equal_item_trees(source in UNIT.damaged(Lexer::Java, STRAYS)) {
        check("/src/C.java", &source)?;
    }

    #[test]
    fn token_soup_has_equal_item_trees(
        source in prop::collection::vec(prop::sample::select(STRAYS), 0..40),
    ) {
        check("/src/C.java", &source.concat())?;
    }

    #[test]
    fn package_info_has_equal_item_trees(
        source in prop_oneof![PACKAGE_INFO.sources(), PACKAGE_INFO.damaged(Lexer::Java, STRAYS)],
    ) {
        check("/src/p/package-info.java", &source)?;
    }

    #[test]
    fn module_info_has_equal_item_trees(
        source in prop_oneof![MODULE_INFO.sources(), MODULE_INFO.damaged(Lexer::Java, STRAYS)],
    ) {
        check("/src/module-info.java", &source)?;
    }
}
