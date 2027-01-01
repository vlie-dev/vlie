// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! Sources that fill the slots of the grammars which the fixtures leave
//! empty. Some of them the syntax analysis rejects;
//! the parser keeps the child for it.

pub(super) const JAVA: &[&str] = &[
    "enum E { A; record R() {} @interface N {} class C {} interface I {} enum F {} }",
    "class C { void m() { for (i = 0, j = 1; i < j; i++, j--) f(); } }",
    "class C { void m() { x = a.@A b; } }",
    "class C { void m() { a <<= 1; a >>>= 1; a |= 1; } }",
    "class C { void m() { { private int a; } { protected int b; } } }",
    "record R(public protected static abstract native int a) { }",
    "record R(synchronized transient volatile strictfp default int a) { }",
    "class C { List<@A ? extends T> x; }",
    "class C { void m() { switch (o) { case A a, B b: f(); case C c, D d -> g(); } } }",
];

pub(super) const KOTLIN: &[&str] = &[
    "@file:A\npackage p;\nimport p.C;\nclass C",
    "public context(a: A) private class C",
    "public context(a: A) private object O",
    "public context(a: A) private typealias T = Int",
    "class C { public context(a: A) private constructor() { } }",
    "class C { public context(a: A) private init { } }",
    "fun f() contract [a, b] { }",
    "fun <T> f() where T : A contract [a, b] { }",
    "val @A Int.x: @B suspend () -> Int get() = 1",
    "val x: Int get(): @A Int contract [a, b] = 1",
    "var x: Int set(v): @A Unit contract [a, b] { }",
    "val x: Int get(): @A suspend () -> Int = 1",
    "var x: Int set(v): @A suspend () -> Unit { }",
    "val x: Int field: @A suspend () -> Unit = 1",
    "val x: Int field: @A Int = 1",
    "class C(val a: @A Int, val b: @A suspend () -> Int)",
    "fun f(a: @A Int, b: @A suspend () -> Int) { }",
    "fun f() { a as @A Int; a as @A suspend () -> Int }",
    "fun f() { a is @A Int; a is @A suspend () -> Int }",
    "class C : I { fun f() { super<@A I>.f(); super<@A suspend () -> Int>.f() } }",
    "suspend context(a: A) private fun(a: Int) { }",
    "val f: context(@A Int, @B Int) () -> Unit = g",
    "val f = suspend fun <T> @A Int.f<U>(a: Int): @A Int where T : A contract [a, b] { }",
    "val f = suspend fun <T> f<U>(a: Int): @A Int contract [a, b] where T : A = 1",
    "val f = fun(): @A suspend () -> Int contract [a, b] = 1",
    "val f = fun() contract [a, b] { }",
    "val f: () -> @A Int = g",
    "val f: () -> @A suspend () -> Int = g",
    "val f: (@A suspend () -> Int) = g",
    "fun <T> f(a: T & @A Any, b: T & @A suspend () -> Int) { }",
    "fun f() { when (a) { is @A Int -> 1; is @A suspend () -> Int -> 2; in b -> 3 } }",
    "class C : @A I, @B suspend () -> Unit",
    "val f = { a: @A Int, b: @A suspend () -> Int -> 1 }",
    "fun f() { val (a: @A Int, b: @A suspend () -> Int) = c }",
    "val x: @[A B<Int>.C<Int>(1)] Int = 1",
    "val x = do {} while (true) { 1 }",
    "val x = do {} while (true) l@ { 1 } { 2 }",
    "val x = fun g() {} { 1 }",
];

/// Scripts, whose statements stand in the file itself.
pub(super) const KOTLIN_SCRIPT: &[&str] =
    &["#!/usr/bin/env kotlin\nfor (a in b) { }\nwhile (a) { }\ndo { } while (a)\na = b\nf()\n"];
