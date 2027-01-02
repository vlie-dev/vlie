// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

//! A check that configuration turns off never runs (REQ-3915).
//!
//! For every configurable diagnostic in the descriptor table, a small fixture
//! that exercises its check is analyzed twice: once with the diagnostic on,
//! which must count at least one execution so the second run can't pass by
//! analyzing nothing, and once with it off, which must count none and report
//! none. A configurable diagnostic with no fixture here fails the test, so a
//! new one can't skip the gate.
//!
//! The counters are process-wide, so this file holds a single test and runs
//! as its own binary, where no other test can raise them meanwhile. The
//! fixtures declare every type they use, so the result doesn't depend on the
//! JDK or Kotlin standard library a machine has.

use vlie_test_support as _;

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use vlie_analysis::external::CAPTURED_KINDS;
use vlie_core::{JavaVersion, KotlinVersion, Language, TargetVersions};
use vlie_diagnostics::{
    DiagnosticGroup, DiagnosticKind, LevelTable, PathGlobs, PathLints, PathOverride, Severity, Tier,
};
use vlie_runtime::counters::check_executions;
use vlie_salsa::{DiagnosticsConfig, LanguageVersions, TestDb};

/// The `java.util` types the declared-type advice reads, declared here so the
/// result doesn't depend on the JDK a machine has.
const OPTIONAL: (&str, Language, &str) = (
    "java/util/Optional.java",
    Language::Java,
    "package java.util;\n\npublic class Optional<T> {}\n",
);
const COLLECTION: (&str, Language, &str) = (
    "java/util/Collection.java",
    Language::Java,
    "package java.util;\n\npublic interface Collection<E> {}\n",
);
const LIST: (&str, Language, &str) = (
    "java/util/List.java",
    Language::Java,
    "package java.util;\n\npublic interface List<E> extends Collection<E> {}\n",
);
const ARRAY_LIST: (&str, Language, &str) = (
    "java/util/ArrayList.java",
    Language::Java,
    "package java.util;\n\npublic class ArrayList<E> implements List<E> {}\n",
);

/// The `java.lang` and `java.util` types the library-call advice matches by
/// resolved identity, declared here so the result doesn't depend on the JDK a
/// machine has.
const OBJECT: (&str, Language, &str) = (
    "java/lang/Object.java",
    Language::Java,
    "package java.lang;\n\npublic class Object {\n    public int hashCode() { return 0; }\n}\n",
);
const STRING: (&str, Language, &str) = (
    "java/lang/String.java",
    Language::Java,
    "package java.lang;\n\npublic final class String {}\n",
);
const INTEGER: (&str, Language, &str) = (
    "java/lang/Integer.java",
    Language::Java,
    "package java.lang;\n\npublic final class Integer {\n    public Integer(int value) {}\n    public static Integer valueOf(String s) { return null; }\n    public static Integer valueOf(int i) { return null; }\n    public int intValue() { return 0; }\n    public String toString() { return null; }\n}\n",
);
const OBJECTS: (&str, Language, &str) = (
    "java/util/Objects.java",
    Language::Java,
    "package java.util;\n\npublic final class Objects {\n    public static int hash(Object... values) { return 0; }\n}\n",
);
const DATE: (&str, Language, &str) = (
    "java/util/Date.java",
    Language::Java,
    "package java.util;\n\npublic class Date {\n    public boolean before(Date when) { return false; }\n    public boolean after(Date when) { return false; }\n    public boolean equals(Object other) { return false; }\n}\n",
);

/// Files, as `(path, language, text)`, that run the check for `kind`.
fn fixture(kind: DiagnosticKind) -> &'static [(&'static str, Language, &'static str)] {
    match kind {
        DiagnosticKind::IncompleteClasspath | DiagnosticKind::MissingPlatformLibrary => &[
            ("test/Config.java", Language::Java, "class Config {}"),
        ],
        DiagnosticKind::UnusedImport => &[
            (
                "test/Helper.java",
                Language::Java,
                "package test;\n\npublic class Helper {}\n",
            ),
            (
                "app/User.java",
                Language::Java,
                "package app;\n\nimport test.Helper;\n\nclass User {}\n",
            ),
        ],
        DiagnosticKind::KUnusedImport => &[
            (
                "test/Helper.kt",
                Language::Kotlin,
                "package test\n\nclass Helper\n",
            ),
            (
                "app/User.kt",
                Language::Kotlin,
                "package app\n\nimport test.Helper\n\nclass User\n",
            ),
        ],
        DiagnosticKind::KNullableTypeMultiple => &[(
            "test/nullable.kt",
            Language::Kotlin,
            "package test\n\nclass A\n\nfun f(a: A??) {}\n",
        )],
        DiagnosticKind::KTypeMismatchBasedOnJavaAnnotations => &[
            (
                "javax/annotation/ParametersAreNonnullByDefault.java",
                Language::Java,
                "package javax.annotation;\n\npublic @interface ParametersAreNonnullByDefault {}\n",
            ),
            (
                "test/Item.java",
                Language::Java,
                "package test;\n\npublic class Item {}\n",
            ),
            (
                "test/Api.java",
                Language::Java,
                "package test;\n\nimport javax.annotation.ParametersAreNonnullByDefault;\n\n@ParametersAreNonnullByDefault\npublic class Api {\n    public void accept(Item s) {}\n}\n",
            ),
            (
                "test/usage.kt",
                Language::Kotlin,
                "package test\n\nfun f(api: Api, s: Item?) {\n    api.accept(s)\n}\n",
            ),
        ],
        DiagnosticKind::KReceiverNullabilityMismatchBasedOnJavaAnnotations => &[
            (
                "androidx/annotation/RecentlyNullable.java",
                Language::Java,
                "package androidx.annotation;\n\npublic @interface RecentlyNullable {}\n",
            ),
            (
                "test/Box.java",
                Language::Java,
                "package test;\n\npublic class Box {\n    public int len() { return 0; }\n}\n",
            ),
            (
                "test/Api.java",
                Language::Java,
                "package test;\n\nimport androidx.annotation.RecentlyNullable;\n\npublic class Api {\n    @RecentlyNullable\n    public Box maybe() { return null; }\n}\n",
            ),
            (
                "test/usage.kt",
                Language::Kotlin,
                "package test\n\nfun f(api: Api): Int = api.maybe().len()\n",
            ),
        ],
        DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations => &[
            (
                "kotlin/collections/List.kt",
                Language::Kotlin,
                "package kotlin.collections\n\ninterface List<out E>\n",
            ),
            (
                "java/util/List.java",
                Language::Java,
                "package java.util;\n\npublic interface List<E> {\n    boolean add(E e);\n}\n",
            ),
            (
                "org/jetbrains/annotations/Unmodifiable.java",
                Language::Java,
                "package org.jetbrains.annotations;\n\npublic @interface Unmodifiable {}\n",
            ),
            (
                "test/Box.java",
                Language::Java,
                "package test;\n\npublic class Box {}\n",
            ),
            (
                "test/Api.java",
                Language::Java,
                "package test;\n\nimport java.util.List;\nimport org.jetbrains.annotations.Unmodifiable;\n\npublic class Api {\n    @Unmodifiable\n    public List<Box> list() { return null; }\n}\n",
            ),
            (
                "test/usage.kt",
                Language::Kotlin,
                "package test\n\nfun f(api: Api, b: Box) {\n    api.list().add(b)\n}\n",
            ),
        ],
        DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava => &[
            (
                "test/Box.java",
                Language::Java,
                "package test;\n\npublic class Box {\n    public static <T> T id(T v) { return v; }\n}\n",
            ),
            (
                "test/usage.kt",
                Language::Kotlin,
                "package test\n\nfun f(b: Box?) {\n    val x: Box = Box.id<Box?>(b)\n}\n",
            ),
        ],
        DiagnosticKind::KTypeMismatchWhenFlexibilityChanges => &[
            (
                "java/util/function/Supplier.java",
                Language::Java,
                "package java.util.function;\n\npublic interface Supplier<T> {\n    T get();\n}\n",
            ),
            (
                "test/Item.java",
                Language::Java,
                "package test;\n\npublic class Item {}\n",
            ),
            (
                "test/usage.kt",
                Language::Kotlin,
                "package test\n\nimport java.util.function.Supplier\n\nfun maybe(): Item? = null\n\nfun f(): Supplier<Item> = Supplier { maybe() }\n",
            ),
        ],
        DiagnosticKind::KDuplicateLabel => &[(
            "test/labels.kt",
            Language::Kotlin,
            "package test\n\nfun f() {\n    a@ while (true) {\n        a@ while (true) {\n            break@a\n        }\n    }\n}\n",
        )],
        DiagnosticKind::KWrappedLhsInAssignment => &[(
            "test/wrapped.kt",
            Language::Kotlin,
            "package test\n\nfun f() {\n    var x = 1\n    (x) = 2\n}\n",
        )],
        DiagnosticKind::KOperatorRenamedOnImport => &[
            (
                "a/b/lib.kt",
                Language::Kotlin,
                "package a.b\n\nobject Obj {\n    operator fun Int.plus(other: String) = this\n}\n",
            ),
            (
                "test/main.kt",
                Language::Kotlin,
                "package test\n\nimport a.b.Obj.plus as minus\n",
            ),
        ],
        DiagnosticKind::KTailRecursionInTry => &[(
            "test/tailrec.kt",
            Language::Kotlin,
            "package test\n\ntailrec fun f(n: Int): Int {\n    try {\n        return f(n - 1)\n    } finally {\n    }\n}\n",
        )],
        DiagnosticKind::UnusedLocalVariable => &[(
            "test/Unused.java",
            Language::Java,
            "package test;\n\nclass Unused {\n    void f() {\n        int x = 1;\n    }\n}\n",
        )],
        DiagnosticKind::DeadStore => &[(
            "test/Dead.java",
            Language::Java,
            "package test;\n\nclass Dead {\n    int f() {\n        int x = 1;\n        x = 2;\n        return x;\n    }\n}\n",
        )],
        DiagnosticKind::OptionalAsFieldOrParameterType => &[
            OPTIONAL,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.Optional;\n\nclass Advice {\n    Optional<String> name;\n}\n",
            ),
        ],
        DiagnosticKind::ReturnsNullInsteadOfEmpty => &[
            COLLECTION,
            LIST,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.List;\n\nclass Advice {\n    List<String> names() {\n        return null;\n    }\n}\n",
            ),
        ],
        DiagnosticKind::OptionalOfCollection => &[
            OPTIONAL,
            COLLECTION,
            LIST,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.List;\nimport java.util.Optional;\n\nclass Advice {\n    Optional<List<String>> names;\n}\n",
            ),
        ],
        DiagnosticKind::NestedOptionalType => &[
            OPTIONAL,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.Optional;\n\nclass Advice {\n    Optional<Optional<String>> name;\n}\n",
            ),
        ],
        DiagnosticKind::OptionalAsCollectionElement => &[
            OPTIONAL,
            COLLECTION,
            LIST,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.List;\nimport java.util.Optional;\n\nclass Advice {\n    List<Optional<String>> names;\n}\n",
            ),
        ],
        DiagnosticKind::MutableStaticFinalCollection => &[
            COLLECTION,
            LIST,
            ARRAY_LIST,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.ArrayList;\nimport java.util.List;\n\nclass Advice {\n    static final List<String> NAMES = new ArrayList<>();\n}\n",
            ),
        ],
        DiagnosticKind::TemporaryObjectOnStringParse => &[
            OBJECT,
            STRING,
            INTEGER,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nclass Advice {\n    int parse(String s) {\n        return Integer.valueOf(s).intValue();\n    }\n}\n",
            ),
        ],
        DiagnosticKind::TemporaryObjectOnToString => &[
            OBJECT,
            STRING,
            INTEGER,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nclass Advice {\n    String text(int i) {\n        return Integer.valueOf(i).toString();\n    }\n}\n",
            ),
        ],
        DiagnosticKind::ManualPrimitiveHashCode => &[(
            "test/Advice.java",
            Language::Java,
            "package test;\n\nclass Advice {\n    int hash(long v) {\n        return (int) (v ^ (v >>> 32));\n    }\n}\n",
        )],
        DiagnosticKind::HashOfHashCode => &[
            OBJECT,
            OBJECTS,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.Objects;\n\nclass Advice {\n    int hash(Object value) {\n        return Objects.hash(value.hashCode());\n    }\n}\n",
            ),
        ],
        DiagnosticKind::DoubleDateComparison => &[
            OBJECT,
            DATE,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nimport java.util.Date;\n\nclass Advice {\n    boolean notAfter(Date d, Date x) {\n        return d.before(x) || d.equals(x);\n    }\n}\n",
            ),
        ],
        DiagnosticKind::ManualHashCombination => &[
            OBJECT,
            (
                "test/Advice.java",
                Language::Java,
                "package test;\n\nclass Advice {\n    int a;\n    int b;\n\n    public int hashCode() {\n        int result = 1;\n        result = 31 * result + a;\n        result = 31 * result + b;\n        return result;\n    }\n}\n",
            ),
        ],
        DiagnosticKind::KUnusedVariable => &[(
            "test/unused.kt",
            Language::Kotlin,
            "package test\n\nfun f() {\n    val x = 1\n}\n",
        )],
        DiagnosticKind::KVariableNeverRead => &[(
            "test/neverread.kt",
            Language::Kotlin,
            "package test\n\nfun f() {\n    var x = 1\n    x = 2\n}\n",
        )],
        DiagnosticKind::KAssignedValueIsNeverRead => &[(
            "test/assigned.kt",
            Language::Kotlin,
            "package test\n\nfun f(): Int {\n    var x = 1\n    x = 2\n    x = 3\n    return x\n}\n",
        )],
        DiagnosticKind::KVariableInitializerIsRedundant => &[(
            "test/initializer.kt",
            Language::Kotlin,
            "package test\n\nfun f(): Int {\n    var x = 1\n    x = 2\n    return x\n}\n",
        )],
        DiagnosticKind::KRedundantReturnUnitType => &[(
            "test/returnunit.kt",
            Language::Kotlin,
            "package test\n\nfun f(): Unit {\n}\n",
        )],
        DiagnosticKind::KRedundantSetterParameterType => &[(
            "test/setter.kt",
            Language::Kotlin,
            "package test\n\nvar x: Int = 0\n    set(v: Int) {\n        field = v\n    }\n",
        )],
        DiagnosticKind::KUnreachableCode => &[(
            "test/unreachable.kt",
            Language::Kotlin,
            "package test\n\nfun f(): Int {\n    return 1\n    val y = 2\n}\n",
        )],
        DiagnosticKind::UnreachableStatement => &[(
            "test/Unreachable.java",
            Language::Java,
            "package test; class Unreachable { int f() { return 1; return 2; } }",
        )],
        DiagnosticKind::KRedundantProjection => &[(
            "test/projection.kt",
            Language::Kotlin,
            "package test\n\nclass A\n\nclass Producer<out T>(val value: T)\n\nfun f(p: Producer<out A>) {}\n",
        )],
        DiagnosticKind::KPlatformTypeCoercion => &[
            (
                "test/Box.java",
                Language::Java,
                "package test;\n\npublic class Box {\n    public Box next() {\n        return this;\n    }\n}\n",
            ),
            (
                "test/consumer.kt",
                Language::Kotlin,
                "package test\n\nfun f(box: Box): Box {\n    val b: Box = box.next()\n    box.next().next()\n    return box.next()\n}\n",
            ),
        ],
        DiagnosticKind::UncheckedOverrideThrows => &[
            (
                "java/lang/Throwable.java",
                Language::Java,
                "package java.lang;\n\npublic class Throwable {}\n",
            ),
            (
                "java/lang/Exception.java",
                Language::Java,
                "package java.lang;\n\npublic class Exception extends Throwable {}\n",
            ),
            (
                "java/lang/RuntimeException.java",
                Language::Java,
                "package java.lang;\n\npublic class RuntimeException extends Exception {}\n",
            ),
            (
                "test/Override.java",
                Language::Java,
                "package test;\n\nclass Base {\n    <T extends Exception> void run() throws T {}\n}\n\nclass Plain extends Base {\n    void run() throws Exception {}\n}\n",
            ),
        ],
        DiagnosticKind::InexactVarargsArgument => &[
            (
                "java/lang/Object.java",
                Language::Java,
                "package java.lang;\n\npublic class Object {}\n",
            ),
            (
                "test/Log.java",
                Language::Java,
                "package test;\n\nclass Log {\n    void print(Object... values) {}\n\n    void run() {\n        print(null);\n    }\n}\n",
            ),
        ],
        DiagnosticKind::ModuleNameTerminalDigits => &[(
            "app2/module-info.java",
            Language::Java,
            "module app2 {\n}\n",
        )],
        DiagnosticKind::EmptyOrMissingOpenedPackage => &[
            (
                "app/module-info.java",
                Language::Java,
                "module app {\n    opens com.missing;\n}\n",
            ),
            (
                "app/com/app/A.java",
                Language::Java,
                "package com.app;\n\npublic class A {}\n",
            ),
        ],
        DiagnosticKind::ProvidedServiceNotExportedOrUsed => &[
            (
                "app/module-info.java",
                Language::Java,
                "module app {\n    provides com.app.Codec with com.app.Plain;\n}\n",
            ),
            (
                "app/com/app/Codec.java",
                Language::Java,
                "package com.app;\n\npublic interface Codec {}\n",
            ),
            (
                "app/com/app/Plain.java",
                Language::Java,
                "package com.app;\n\npublic class Plain implements Codec {}\n",
            ),
        ],
        DiagnosticKind::QualifiedTargetModuleNotFound => &[
            (
                "app/module-info.java",
                Language::Java,
                "module app {\n    exports com.app to nope;\n}\n",
            ),
            (
                "app/com/app/A.java",
                Language::Java,
                "package com.app;\n\npublic class A {}\n",
            ),
        ],
        DiagnosticKind::RequiresDeprecatedModule => &[
            (
                "old/module-info.java",
                Language::Java,
                "@Deprecated\nmodule old {}\n",
            ),
            (
                "app/module-info.java",
                Language::Java,
                "module app {\n    requires old;\n}\n",
            ),
        ],
        DiagnosticKind::RequiresModuleDeprecatedForRemoval => &[
            (
                "old/module-info.java",
                Language::Java,
                "@Deprecated(forRemoval = true)\nmodule old {}\n",
            ),
            (
                "app/module-info.java",
                Language::Java,
                "module app {\n    requires old;\n}\n",
            ),
        ],
        DiagnosticKind::RequiresAutomaticModule => &[(
            "app/module-info.java",
            Language::Java,
            "module app {\n    requires auto;\n}\n",
        )],
        DiagnosticKind::RequiresTransitiveAutomaticModule => &[(
            "app/module-info.java",
            Language::Java,
            "module app {\n    requires transitive auto;\n}\n",
        )],
        DiagnosticKind::JExtraneousSemicolonBeforeImport => &[(
            "test/Imports.java",
            Language::Java,
            "package test;\n\nimport java.util.List;;\nimport java.util.Map;\n\nclass Imports {}\n",
        )],
        DiagnosticKind::RestrictedTypeNameBelowRelease => &[(
            "test/Names.java",
            Language::Java,
            "package test;\n\nclass Names {\n    class var {}\n}\n",
        )],
        DiagnosticKind::RestrictedTypeReference => &[(
            "test/Names.java",
            Language::Java,
            "package test;\n\nclass Names {\n    yield make() { return null; }\n}\n",
        )],
        DiagnosticKind::FutureRestrictedTypeName => &[(
            "test/Names.java",
            Language::Java,
            "package test;\n\nclass Names {\n    class sealed {}\n}\n",
        )],
        DiagnosticKind::FutureYieldStatement => &[(
            "test/Steps.java",
            Language::Java,
            "package test;\n\nclass Steps {\n    void yield(int step) {}\n\n    void run() {\n        yield(1);\n    }\n}\n",
        )],
        DiagnosticKind::UnderscoreIdentifierBelowRelease9 => &[(
            "test/Names.java",
            Language::Java,
            "package test;\n\nclass Names {\n    int _ = 1;\n}\n",
        )],
        DiagnosticKind::ForRemovalApiUse => &[(
            "test/Workers.java",
            Language::Java,
            "package test;\n\nclass Workers {\n    void run() {}\n\n    void go() {\n        run();\n    }\n}\n",
        )],
        DiagnosticKind::DuplicatePackageInfo => {
            &[("test/package-info.java", Language::Java, "package test;\n")]
        }
        DiagnosticKind::RestrictedMethodUse => &[(
            "test/Workers.java",
            Language::Java,
            "package test;\n\nclass Workers {\n    void run() {}\n\n    void go() {\n        run();\n    }\n}\n",
        )],
        DiagnosticKind::PreviewApiReflectiveUse => &[(
            "test/Holder.java",
            Language::Java,
            "package test;\n\nclass Other {}\n\nclass Holder {\n    Other other;\n}\n",
        )],
        DiagnosticKind::InternalProprietaryApiUse => &[(
            "test/Holder.java",
            Language::Java,
            "package test;\n\nclass Other {}\n\nclass Holder {\n    Other other;\n}\n",
        )],
        DiagnosticKind::TryResourceCloseMayBeInterrupted => &[(
            "test/Res.java",
            Language::Java,
            "package test;\n\nclass Res {\n    public void close() {}\n}\n",
        )],
        DiagnosticKind::DeprecatedApiUse => &[(
            "test/Workers.java",
            Language::Java,
            "package test;\n\nclass Workers {\n    void run() {}\n\n    void go() {\n        run();\n    }\n}\n",
        )],
        DiagnosticKind::SynchronizedOnValueBasedClass => &[(
            "test/Locks.java",
            Language::Java,
            "package test;\n\nclass Locks {\n    void run(Locks lock) {\n        synchronized (lock) {\n        }\n    }\n}\n",
        )],
        DiagnosticKind::ValueBasedWhereIdentityExpected => &[(
            "test/Refs.java",
            Language::Java,
            "package test;\n\nclass Refs {\n    Refs field;\n\n    void run(Refs other) {\n        var copy = other;\n        run(copy);\n    }\n}\n",
        )],
        DiagnosticKind::RawTypeUse
        | DiagnosticKind::UncheckedAssignment
        | DiagnosticKind::UncheckedCast
        | DiagnosticKind::UncheckedCallOnRawType => &[(
            "test/Box.java",
            Language::Java,
            "package test;\n\nclass Box<T> {\n    void put(T value) {}\n\n    void run(Box raw, Object o) {\n        Box<String> typed = raw;\n        Box<String> cast = (Box<String>) o;\n        raw.put(o);\n    }\n}\n",
        )],
        DiagnosticKind::UncheckedGenericArrayCreation
        | DiagnosticKind::UncheckedMethodInvocation => &[(
            "test/Calls.java",
            Language::Java,
            "package test;\n\nclass Box<T> {}\n\nclass Calls {\n    static <T> void take(T... ts) {}\n    static void plain(Box<Box<?>> b) {}\n\n    void run(Box<Box<?>> typed, Box raw) {\n        take(typed, typed);\n        plain(raw);\n    }\n}\n",
        )],
        DiagnosticKind::UncheckedAssignToField => &[(
            "test/Boxes.java",
            Language::Java,
            "package test;\n\nclass Box<T> {\n    T value;\n}\n\nclass Boxes {\n    void run(Box raw) {\n        raw.value = \"x\";\n    }\n}\n",
        )],
        DiagnosticKind::RedundantDiamondArguments
        | DiagnosticKind::RedundantLocalType
        | DiagnosticKind::RedundantMethodTypeArguments => &[(
            "test/Finds.java",
            Language::Java,
            "package test;\n\nclass Finds<X> {\n    Finds<String> field = new Finds<String>();\n\n    <Z> Z same(Z z) {\n        return z;\n    }\n\n    void run() {\n        String name = \"\";\n        Object s = this.<String>same(\"\");\n    }\n}\n",
        )],
        DiagnosticKind::AccessToMemberFromSerializableLambda
        | DiagnosticKind::AccessToMemberFromSerializableElement => &[
            (
                "java/io/Serializable.java",
                Language::Java,
                "package java.io;\n\npublic interface Serializable {}\n",
            ),
            (
                "test/Tasks.java",
                Language::Java,
                "package test;\n\nclass Tasks {\n    interface Task extends Runnable, java.io.Serializable {}\n\n    String field;\n\n    Task task() {\n        return () -> field.length();\n    }\n}\n",
            ),
        ],
        DiagnosticKind::AnonymousClassCouldBeLambda => &[(
            "test/Tasks.java",
            Language::Java,
            "package test;\n\ninterface Task {\n    void run();\n}\n\nclass Tasks {\n    Task task = new Task() {\n        public void run() {}\n    };\n}\n",
        )],
        DiagnosticKind::StaticAccessThroughInstance => &[(
            "test/Counter.java",
            Language::Java,
            "package test;\n\nclass Counter {\n    static int total;\n\n    void run(Counter other) {\n        other.total = 1;\n    }\n}\n",
        )],
        DiagnosticKind::StaticMemberOfUnnamedClassThroughInstance => &[(
            "test/Registry.java",
            Language::Java,
            "package test;\n\nclass Registry {\n    void run() {\n        var helper = new Object() {\n            static void reset() {}\n        };\n        helper.reset();\n    }\n}\n",
        )],
        DiagnosticKind::QualifiedForwardReference => &[(
            "test/Settings.java",
            Language::Java,
            "package test;\n\nclass Settings {\n    static int first = Settings.second;\n    static int second;\n}\n",
        )],
        DiagnosticKind::QualifiedSelfReference => &[(
            "test/Own.java",
            Language::Java,
            "package test;\n\nclass Own {\n    static int first = Own.first;\n}\n",
        )],
        DiagnosticKind::CompoundAssignmentNarrowing => &[(
            "test/Sums.java",
            Language::Java,
            "package test;\n\nclass Sums {\n    void run(int k) {\n        k += 2L;\n    }\n}\n",
        )],
        DiagnosticKind::RedundantCast => &[(
            "test/Casts.java",
            Language::Java,
            "package test;\n\nclass Casts {\n    int run(int k) {\n        return (int) k;\n    }\n}\n",
        )],
        DiagnosticKind::EqualsWithoutHashCode => &[(
            "test/Point.java",
            Language::Java,
            "package test;\n\nclass Point {\n    public boolean equals(Object other) {\n        return false;\n    }\n}\n",
        )],
        DiagnosticKind::TrailingWhitespaceInTextBlock
        | DiagnosticKind::InconsistentTextBlockIndentation => &[(
            "test/Blocks.java",
            Language::Java,
            "package test;\n\nclass Blocks {\n    String s = \"\"\"\n            spaces  \n\t\t\ttabs\n            \"\"\";\n}\n",
        )],
        DiagnosticKind::MissingExplicitConstructor => &[
            (
                "m/module-info.java",
                Language::Java,
                "module m {\n    exports q;\n}\n",
            ),
            (
                "m/q/Out.java",
                Language::Java,
                "package q;\n\npublic class Out {}\n",
            ),
        ],
        DiagnosticKind::ExportedApiTypeNotAccessible
        | DiagnosticKind::ExportedApiTypeNotExported
        | DiagnosticKind::ExportedApiTypeQualifiedExport
        | DiagnosticKind::ExportedApiTypeNotRequiredTransitive => &[
            (
                "lib/module-info.java",
                Language::Java,
                "module lib {\n    exports lib.a;\n}\n",
            ),
            (
                "lib/lib/a/LA.java",
                Language::Java,
                "package lib.a;\n\npublic class LA {}\n",
            ),
            (
                "m/module-info.java",
                Language::Java,
                "module m {\n    requires lib;\n    exports q;\n    exports r to lib;\n}\n",
            ),
            (
                "m/r/R.java",
                Language::Java,
                "package r;\n\npublic class R {}\n",
            ),
            (
                "m/s/S.java",
                Language::Java,
                "package s;\n\npublic class S {}\n",
            ),
            (
                "m/q/Api.java",
                Language::Java,
                "package q;\n\npublic class Api {\n    public Hidden hidden;\n    public s.S unexported;\n    public r.R qualified;\n    public lib.a.LA other;\n}\n\nclass Hidden {}\n",
            ),
        ],
        DiagnosticKind::PossibleThisEscape => &[(
            "test/Widget.java",
            Language::Java,
            "package test;\n\npublic class Widget {\n    public Widget() {\n        init();\n    }\n\n    public void init() {}\n}\n",
        )],
        DiagnosticKind::AuxiliaryClassUse => &[
            (
                "test/Y.java",
                Language::Java,
                "package test;\n\npublic class Y {}\n\nclass Helper {\n    static int v;\n}\n",
            ),
            (
                "test/U.java",
                Language::Java,
                "package test;\n\nclass U {\n    Helper h;\n    int k() {\n        return Helper.v;\n    }\n}\n",
            ),
        ],
        DiagnosticKind::DanglingDocComment => &[(
            "test/Docs.java",
            Language::Java,
            "package test;\n\n/** one */\n/** two */\nclass Docs {}\n",
        )],
        DiagnosticKind::OverrideDropsVarargs => &[(
            "test/Sub.java",
            Language::Java,
            "package test;\n\nclass Base {\n    void v(int... a) {}\n}\n\nclass Sub extends Base {\n    void v(int[] a) {}\n}\n",
        )],
        DiagnosticKind::OverrideAddsVarargs => &[(
            "test/Sub.java",
            Language::Java,
            "package test;\n\nclass Base {\n    void v(int[] a) {}\n}\n\nclass Sub extends Base {\n    void v(int... a) {}\n}\n",
        )],
        DiagnosticKind::PotentiallyAmbiguousOverload => &[(
            "test/Overloads.java",
            Language::Java,
            "package test;\n\ninterface Take {\n    void take(int value);\n}\n\ninterface Keep {\n    void keep(int value);\n}\n\nclass Overloads {\n    void m(Take t) {}\n    void m(Keep k) {}\n}\n",
        )],
        DiagnosticKind::UncheckedOverrideReturn => &[(
            "test/Raw.java",
            Language::Java,
            "package test;\n\nclass Item {}\n\nclass Box<T> {}\n\nclass Base {\n    Box<Item> box() { return null; }\n}\n\nclass Raw extends Base {\n    Box box() { return null; }\n}\n",
        )],
        DiagnosticKind::IneffectiveDeprecatedAnnotation => &[(
            "test/Holder.java",
            Language::Java,
            "package test;\n\nclass Holder {\n    void run(@Deprecated int p) {}\n}\n",
        )],
        DiagnosticKind::RedundantSafeVarargs
        | DiagnosticKind::UnsafeVarargsParameterUse
        | DiagnosticKind::PossibleHeapPollutionVarargs => &[(
            "test/Holder.java",
            Language::Java,
            "package test;\n\nclass Holder {\n    @SafeVarargs\n    static void ints(int... xs) {}\n    @SafeVarargs\n    static <T> T[] back(T... ys) {\n        return ys;\n    }\n    static <T> void typed(T... zs) {}\n}\n",
        )],
        DiagnosticKind::ExplicitCloseOfTryResource | DiagnosticKind::UnusedTryResource => &[(
            "test/Files.java",
            Language::Java,
            "package test;\n\nclass Res implements AutoCloseable {\n    public void close() {}\n}\n\nclass Files {\n    void run() {\n        try (Res res = new Res()) {\n            res.close();\n        }\n        try (Res idle = new Res()) {\n        }\n    }\n}\n",
        )],
        DiagnosticKind::CaseFallThrough => &[(
            "test/Steps.java",
            Language::Java,
            "package test;\n\nclass Steps {\n    void run(int x) {\n        switch (x) {\n            case 1:\n                x++;\n            default:\n                x--;\n        }\n    }\n}\n",
        )],
        DiagnosticKind::FinallyCannotComplete => &[(
            "test/Cleanup.java",
            Language::Java,
            "package test;\n\nclass Cleanup {\n    void run() {\n        try {\n        } finally {\n            return;\n        }\n    }\n}\n",
        )],
        DiagnosticKind::EmptyIfBody => &[(
            "test/Checks.java",
            Language::Java,
            "package test;\n\nclass Checks {\n    void run(int x) {\n        if (x > 1) ;\n    }\n}\n",
        )],
        DiagnosticKind::DivisionByConstantZero => &[(
            "test/Maths.java",
            Language::Java,
            "package test;\n\nclass Maths {\n    int run(int x) {\n        return x / 0;\n    }\n}\n",
        )],
        DiagnosticKind::KDivisionByZero => &[(
            "test/maths.kt",
            Language::Kotlin,
            "package test\n\nfun run(x: Int): Int {\n    return x / 0\n}\n",
        )],
        DiagnosticKind::KEmptyRange => &[(
            "test/range.kt",
            Language::Kotlin,
            "package test\n\nfun run(): Any {\n    return 10..1\n}\n",
        )],
        DiagnosticKind::KTrimMarginBlankPrefix => &[(
            "test/margin.kt",
            Language::Kotlin,
            "package test\n\nfun run(text: String): String {\n    return text.trimMargin(\" \")\n}\n",
        )],
        DiagnosticKind::MissingSerialVersionUid | DiagnosticKind::InvalidSerialVersionUid => &[
            (
                "java/io/Serializable.java",
                Language::Java,
                "package java.io;\n\npublic interface Serializable {}\n",
            ),
            (
                "test/Plain.java",
                Language::Java,
                "package test;\n\nclass Plain implements java.io.Serializable {\n    static long serialVersionUID = 1L;\n}\n\nclass Bare implements java.io.Serializable {}\n",
            ),
        ],
        DiagnosticKind::SerialMethodNotPrivate
        | DiagnosticKind::SerialMethodNotInstance
        | DiagnosticKind::SerialMethodReturnType
        | DiagnosticKind::SerialMethodParameters
        | DiagnosticKind::IneffectiveSerialPersistentFields
        | DiagnosticKind::IneffectiveSerialMemberInEnum
        | DiagnosticKind::IneffectiveSerialMemberInRecord
        | DiagnosticKind::IneffectiveSerialMemberInExternalizable
        | DiagnosticKind::IneffectiveSerialMemberInInterface
        | DiagnosticKind::SerialMethodUnexpectedException
        | DiagnosticKind::SerializableWithInaccessibleSuperConstructor
        | DiagnosticKind::ExternalizableWithoutPublicNoArgConstructor
        | DiagnosticKind::NonPrivateSerialMethodInInterface
        | DiagnosticKind::IneffectiveSerialDefaultMethod => &[
            (
                "java/io/Serializable.java",
                Language::Java,
                "package java.io;\n\npublic interface Serializable {}\n",
            ),
            (
                "test/Stream.java",
                Language::Java,
                "package test;\n\nclass Stream implements java.io.Serializable {\n    public static int writeObject() { return 0; }\n    static Object serialPersistentFields = null;\n}\n\nenum Kind {\n    A;\n    private void readObject() {}\n}\n\nrecord Pair(int a) implements java.io.Serializable {\n    private void readObject() {}\n}\n\ninterface Sink extends java.io.Serializable {\n    Object serialPersistentFields = null;\n}\n",
            ),
        ],
        DiagnosticKind::NonSerializableInstanceField => &[
            (
                "java/io/Serializable.java",
                Language::Java,
                "package java.io;\n\npublic interface Serializable {}\n",
            ),
            (
                "test/Holder.java",
                Language::Java,
                "package test;\n\nclass Other {}\n\nclass Holder implements java.io.Serializable {\n    Other other;\n}\n",
            ),
        ],
        DiagnosticKind::JRedundantStrictfp => &[(
            "test/Calc.java",
            Language::Java,
            "package test;\n\nstrictfp class Calc {}\n",
        )],
        DiagnosticKind::JMissingDeprecatedAnnotation => &[(
            "test/Old.java",
            Language::Java,
            "package test;\n\n/** @deprecated */\nclass Old {}\n",
        )],
        DiagnosticKind::UnreachableCatch => &[
            (
                "java/lang/Throwable.java",
                Language::Java,
                "package java.lang;\n\npublic class Throwable {}\n",
            ),
            (
                "java/lang/Exception.java",
                Language::Java,
                "package java.lang;\n\npublic class Exception extends Throwable {}\n",
            ),
            (
                "java/lang/RuntimeException.java",
                Language::Java,
                "package java.lang;\n\npublic class RuntimeException extends Exception {}\n",
            ),
            (
                "java/lang/Error.java",
                Language::Java,
                "package java.lang;\n\npublic class Error extends Throwable {}\n",
            ),
            (
                "test/Reader.java",
                Language::Java,
                "package test;\n\nclass Broad extends Exception {}\n\nclass Narrow extends Broad {}\n\nclass Reader {\n    void open() throws Narrow {}\n\n    void read() {\n        try {\n            open();\n        } catch (Narrow e) {\n        } catch (Broad e) {\n        }\n    }\n}\n",
            ),
        ],
        DiagnosticKind::ObsoleteSourceLevel
        | DiagnosticKind::ObsoleteTargetLevel
        | DiagnosticKind::ObsoleteLevelSuppression
        | DiagnosticKind::SourceLevelWithoutBootClassPath
        | DiagnosticKind::SourceLevelWithoutSystemModules
        | DiagnosticKind::AddOpensIgnored
        | DiagnosticKind::PathElementNotFound
        | DiagnosticKind::BadNameForOptionIgnored
        | DiagnosticKind::ModuleForOptionNotFound
        | DiagnosticKind::ProcessorWarning
        | DiagnosticKind::ProcessorFileInLastRound
        | DiagnosticKind::ProcessorFileReopening
        | DiagnosticKind::ProcessorIllegalFileName
        | DiagnosticKind::ProcessorSuspiciousClassName
        | DiagnosticKind::ProcessorTypeRecreate
        | DiagnosticKind::ProcessorUnclosedTypeFiles
        | DiagnosticKind::ProcessorDuplicateOptionName
        | DiagnosticKind::ProcessorDuplicateSupportedAnnotation
        | DiagnosticKind::ProcessorUseImplicit
        | DiagnosticKind::ProcOnlyWithoutProcessors
        | DiagnosticKind::ProcessorIncompatibleSourceVersion
        | DiagnosticKind::ProcessorRedundantTypesWithWildcard
        | DiagnosticKind::ProcessorMalformedSupportedString
        | DiagnosticKind::ProcessorUnmatchedOptions
        | DiagnosticKind::ProcessorAnnotationsWithoutProcessors
        | DiagnosticKind::ProcPackageDoesNotExist => &[(
            "test/Old.java",
            Language::Java,
            "package test;\n\nclass Old {}\n",
        )],
        DiagnosticKind::PreviewFeatureUse => &[(
            "test/Flags.java",
            Language::Java,
            "package test;\n\nclass Flags {\n    boolean test(Object o) {\n        return o instanceof int i;\n    }\n}\n",
        )],
        DiagnosticKind::DocBadEntity
        | DiagnosticKind::DocBadInlineTag
        | DiagnosticKind::DocGtExpected
        | DiagnosticKind::DocIdentifierExpected
        | DiagnosticKind::DocInvalidHtml
        | DiagnosticKind::DocMalformedHtml
        | DiagnosticKind::DocMissingSemicolon
        | DiagnosticKind::DocNoContent
        | DiagnosticKind::DocNoTagName
        | DiagnosticKind::DocNoTitle
        | DiagnosticKind::DocNoUrl
        | DiagnosticKind::DocRefAnnotationsNotAllowed
        | DiagnosticKind::DocRefBadParens
        | DiagnosticKind::DocRefSyntaxError
        | DiagnosticKind::DocRefUnexpectedInput
        | DiagnosticKind::DocUnexpectedContent
        | DiagnosticKind::DocUnterminatedInlineTag
        | DiagnosticKind::DocUnterminatedSignature
        | DiagnosticKind::DocMissingComment
        | DiagnosticKind::DocDefaultConstructor
        | DiagnosticKind::DocEmptyMainDescription
        | DiagnosticKind::DocMissingParam => &[(
            "test/Doc.java",
            Language::Java,
            "package test;\n\n/** Fish & chips.\n * @param x */\nclass Doc {\n    void run(int y) {}\n}\n",
        )],
        // One comment per check of the `reference` group.
        DiagnosticKind::UnresolvedDocReference
        | DiagnosticKind::DocParamNamesNoParameter
        | DiagnosticKind::ThrowsTagForUndeclaredException
        | DiagnosticKind::DocValueTagInvalid
        | DiagnosticKind::DocParamInvalid
        | DiagnosticKind::DocReturnInvalid
        | DiagnosticKind::DocThrowsInvalid
        | DiagnosticKind::DocProvidesInvalid
        | DiagnosticKind::DocUsesInvalid
        | DiagnosticKind::DocServiceNotFound
        | DiagnosticKind::DocRefInMissingModule => &[(
            "test/Doc.java",
            Language::Java,
            "package test;\n\n/** {@link Missing} {@link no.mod/Other}\n * @uses Missing */\nclass Doc {\n    /** {@value} @param z @throws java.io.IOException */\n    void run() {}\n\n    /** @return r @throws String @provides Missing */\n    int f;\n}\n",
        )],
        // The class files a compilation reads are checked once per
        // compilation, whatever file it compiles (ADR-0581).
        DiagnosticKind::ClassFileBigMajorVersion
        | DiagnosticKind::ClassFileFutureAttribute
        | DiagnosticKind::ClassFileInvalidUtf8
        | DiagnosticKind::PreviewClassFileUse
        | DiagnosticKind::UnknownEnumConstantReason
        | DiagnosticKind::UnknownEnumConstant
        // What the processor plugins record is read once per Java file
        // (ADR-0686, ADR-0687).
        | DiagnosticKind::ExtensionFailed
        | DiagnosticKind::ExtensionError
        | DiagnosticKind::ExtensionWarning => &[(
            "test/Reader.java",
            Language::Java,
            "package test;\n\nclass Reader {\n    String name;\n}\n",
        )],
        other => panic!(
            "{} {} is configurable but has no fixture here; add one that runs its check",
            other.code(),
            other.name()
        ),
    }
}

/// The Java release `kind`'s fixture targets, for a check that runs only
/// below the latest one.
fn java_release(kind: DiagnosticKind) -> Option<JavaVersion> {
    match kind {
        DiagnosticKind::JExtraneousSemicolonBeforeImport
        | DiagnosticKind::SourceLevelWithoutSystemModules => Some(JavaVersion::V17),
        DiagnosticKind::RestrictedTypeNameBelowRelease
        | DiagnosticKind::RestrictedTypeReference
        | DiagnosticKind::FutureRestrictedTypeName
        | DiagnosticKind::UnderscoreIdentifierBelowRelease9
        | DiagnosticKind::FutureYieldStatement
        | DiagnosticKind::ObsoleteSourceLevel
        | DiagnosticKind::ObsoleteTargetLevel
        | DiagnosticKind::ObsoleteLevelSuppression
        | DiagnosticKind::SourceLevelWithoutBootClassPath => Some(JavaVersion(8)),
        _ => None,
    }
}

/// The Kotlin language version `kind`'s fixture targets, for a warning gated
/// off by a language feature enabled in the latest version.
fn kotlin_version(kind: DiagnosticKind) -> Option<KotlinVersion> {
    match kind {
        DiagnosticKind::KNullabilityMismatchBasedOnExplicitTypeArgumentsForJava => {
            Some(KotlinVersion::V2_3)
        }
        DiagnosticKind::KTypeMismatchWhenFlexibilityChanges => Some(KotlinVersion::V2_0),
        // From Kotlin 2.5 the read-only type of an `@Unmodifiable` collection
        // is enforced, so the warning on a mutating call is gone.
        DiagnosticKind::KReceiverMutabilityMismatchBasedOnJavaAnnotations => {
            Some(KotlinVersion::V2_4)
        }
        _ => None,
    }
}

/// Whether `kind`'s check runs once for a compilation's options or class
/// files, whether or not the compilation holds a file where it reports.
fn compilation_wide_check(kind: DiagnosticKind) -> bool {
    matches!(
        kind,
        DiagnosticKind::IncompleteClasspath
            | DiagnosticKind::MissingPlatformLibrary
            | DiagnosticKind::AddOpensIgnored
            | DiagnosticKind::PathElementNotFound
            | DiagnosticKind::BadNameForOptionIgnored
            | DiagnosticKind::ModuleForOptionNotFound
            | DiagnosticKind::ObsoleteSourceLevel
            | DiagnosticKind::ObsoleteTargetLevel
            | DiagnosticKind::SourceLevelWithoutBootClassPath
            | DiagnosticKind::SourceLevelWithoutSystemModules
            | DiagnosticKind::ProcOnlyWithoutProcessors
            | DiagnosticKind::ProcessorIncompatibleSourceVersion
            | DiagnosticKind::ProcessorRedundantTypesWithWildcard
            | DiagnosticKind::ProcessorMalformedSupportedString
            | DiagnosticKind::ProcessorUnmatchedOptions
            | DiagnosticKind::ProcPackageDoesNotExist
            | DiagnosticKind::ClassFileBigMajorVersion
            | DiagnosticKind::ClassFileFutureAttribute
            | DiagnosticKind::ClassFileInvalidUtf8
            | DiagnosticKind::PreviewClassFileDisabled
            | DiagnosticKind::PreviewClassFileUse
            | DiagnosticKind::UnknownEnumConstantReason
            | DiagnosticKind::UnknownEnumConstant
    )
}

/// How a run configures `kind`.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Setting {
    /// Nothing configured: every diagnostic at its default level.
    Default,
    /// `[lint.rules] "<code>"` set to the diagnostic's own level, which turns
    /// on a javac warning javac keeps off by default (ADR-0394).
    RuleOn,
    /// `[lint.rules] "<code>" = "off"`.
    RuleOff,
    /// `[lint.groups]` overrides for a group-gating check.
    Group {
        broad_on: DiagnosticGroup,
        narrow_off: Option<DiagnosticGroup>,
    },
    /// `--min-severity error`, which drops every level below error.
    ErrorsOnly,
    /// Promote just this warning to meet the error-only reporting threshold.
    Promoted,
}

/// Where a run's fixture lies and how `[lint].generated` is set.
#[derive(Copy, Clone, Debug, PartialEq, Eq)]
enum Placement {
    /// Hand-written source.
    Written,
    /// Under `target/generated-sources/`, with `[lint].generated` unset.
    Generated,
    /// Under `target/generated-sources/`, with `[lint].generated = false`.
    GeneratedOff,
    /// Under `target/generated-sources/`, with `[lint].generated = true`.
    GeneratedOn,
    /// Hand-written source that `[lint].exclude` selects.
    Excluded,
    /// Hand-written source where a `[[lint.overrides]]` entry turns the code
    /// off.
    OverriddenOff,
    /// Hand-written source where a `[[lint.overrides]]` entry turns a group
    /// off.
    GroupOff(DiagnosticGroup),
}

impl Placement {
    /// The path globs of a configuration that puts every fixture file here.
    fn path_lints(self, kind: DiagnosticKind) -> PathLints {
        match self {
            Self::Excluded => path_lints(&["**"], &[]),
            Self::OverriddenOff => path_lints(&[], &[("**", kind, None)]),
            Self::GroupOff(group) => {
                let levels = LevelTable {
                    groups: BTreeMap::from([(group, None)]),
                    ..LevelTable::default()
                };
                let files = PathGlobs::compile(vec!["**".to_owned()]).expect("`**` is valid");
                let entry = PathOverride {
                    files,
                    levels: Arc::new(levels),
                };
                PathLints::new("".into(), "".into(), PathGlobs::default(), [entry].into())
            }
            _ => PathLints::default(),
        }
    }
}

/// Settings by path: `exclude` globs, and an entry for each glob in `entries`
/// that gives one code a setting.
fn path_lints(exclude: &[&str], entries: &[(&str, DiagnosticKind, Option<Severity>)]) -> PathLints {
    let globs = |patterns: &[&str]| {
        PathGlobs::compile(patterns.iter().map(|&p| p.to_owned()).collect())
            .expect("the test's globs are valid")
    };
    let overrides = entries
        .iter()
        .map(|&(glob, kind, setting)| PathOverride {
            files: globs(&[glob]),
            levels: Arc::new(LevelTable {
                rules: BTreeMap::from([(kind.code().to_owned(), setting)]),
                ..LevelTable::default()
            }),
        })
        .collect();
    PathLints::new("".into(), "".into(), globs(exclude), overrides)
}

/// Analyze `kind`'s fixture as hand-written source under `setting`, returning
/// how many times its check ran and how many of its diagnostics came out.
fn run(kind: DiagnosticKind, setting: Setting) -> (u64, usize) {
    let (executions, file, compilation) = run_placed(kind, setting, Placement::Written);
    (executions, file + compilation)
}

/// [`run`] for a fixture at `placement`, counting a file's diagnostics apart
/// from the compilation's, which have no source file to be generated.
fn run_placed(kind: DiagnosticKind, setting: Setting, placement: Placement) -> (u64, usize, usize) {
    let mut db = TestDb::new();
    let files: Vec<_> = fixture(kind)
        .iter()
        .map(|&(path, language, text)| match placement {
            Placement::Written
            | Placement::Excluded
            | Placement::OverriddenOff
            | Placement::GroupOff(_) => db.add_file_at(path, text, language).0,
            Placement::Generated | Placement::GeneratedOff | Placement::GeneratedOn => {
                let path = format!("target/generated-sources/{path}");
                db.add_file_at(&path, text, language).0
            }
        })
        .collect();
    db.seal_workspace();
    if matches!(
        kind,
        DiagnosticKind::IncompleteClasspath | DiagnosticKind::MissingPlatformLibrary
    ) {
        let inner = db.db_mut();
        let incomplete = files.iter().map(|file| file.file_id(inner)).collect();
        let completeness = vlie_salsa::ClasspathCompleteness::new(inner, incomplete);
        inner.set_classpath_completeness(completeness);
        let classpath = vlie_salsa::ClasspathInput::new(inner, Vec::new().into());
        inner.set_classpath(classpath);
    }
    // A preview-only warning arises only in a module that enables preview.
    let preview = matches!(
        kind,
        DiagnosticKind::PreviewFeatureUse | DiagnosticKind::PreviewClassFileUse
    );
    let release = java_release(kind).or(preview.then_some(JavaVersion::LATEST));
    let kotlin = kotlin_version(kind);
    if release.is_some() || kotlin.is_some() {
        let mut versions = TargetVersions::default();
        if let Some(release) = release {
            versions.java = release;
            versions.java_preview = preview;
        }
        if let Some(kotlin) = kotlin {
            versions.kotlin = kotlin;
        }
        let versions = LanguageVersions::new(db.db(), BTreeMap::new(), versions);
        db.db_mut().set_language_versions(versions);
    }

    let mut disabled_rules = BTreeSet::new();
    let mut severity_overrides = BTreeMap::new();
    let mut group_overrides = BTreeMap::new();
    let mut min_severity = None;
    match setting {
        Setting::Default => {}
        Setting::RuleOn => {
            severity_overrides.insert(kind.code().to_string(), kind.default_severity());
        }
        Setting::RuleOff => {
            disabled_rules.insert(kind.code().to_string());
        }
        Setting::Group {
            broad_on,
            narrow_off,
        } => {
            group_overrides.insert(broad_on, Some(Severity::Warning));
            if let Some(off) = narrow_off {
                group_overrides.insert(off, None);
            }
        }
        Setting::ErrorsOnly => min_severity = Some(Severity::Error),
        Setting::Promoted => {
            min_severity = Some(Severity::Error);
            severity_overrides.insert(kind.code().to_string(), Severity::Error);
        }
    }
    let inner = db.db_mut();
    let config = DiagnosticsConfig::builder(
        disabled_rules,
        BTreeSet::new(),
        severity_overrides,
        BTreeMap::new(),
        true,
        None,
        min_severity,
    )
    .lint_generated(placement == Placement::GeneratedOn)
    .path_lints(placement.path_lints(kind))
    .group_overrides(group_overrides)
    .new(inner);
    inner.set_diagnostics_config(config);

    let before = check_executions(kind);
    let reported: usize = files
        .iter()
        .map(|&file| {
            vlie_analysis::all_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind == kind)
                .count()
        })
        .sum();
    // A compilation-level code reports for the compilation, not a file
    // (ADR-0545).
    let compilation = vlie_analysis::compilation_diagnostics(db.db())
        .iter()
        .chain(vlie_analysis::class_file_diagnostics(db.db()).iter())
        .filter(|c| c.diagnostic.kind == kind)
        .count();
    (check_executions(kind) - before, reported, compilation)
}

/// A hard error is reported in generated source however `[lint].generated` is
/// set, and in a file `[lint].exclude` or a `[[lint.overrides]]` entry
/// selects, as it is in hand-written source. Called by the file's one test, as its
/// analysis raises the process-wide counters.
fn assert_hard_errors_in_every_placement() {
    let sources = [
        (
            "test/A.java",
            Language::Java,
            "package test;\n\nclass A {\n    boolean flag = 1;\n}\n",
        ),
        (
            "test/B.kt",
            Language::Kotlin,
            "package test\n\nfun f() {\n    break\n}\n",
        ),
    ];
    for (path, language, text) in sources {
        let errors = |placed: &str, lint_generated: Option<bool>, paths: PathLints| {
            let mut db = TestDb::new();
            let (file, _) = db.add_file_at(&format!("{placed}{path}"), text, language);
            db.seal_workspace();
            if lint_generated.is_some() || !paths.is_empty() {
                let inner = db.db_mut();
                let config = DiagnosticsConfig::builder(
                    BTreeSet::new(),
                    BTreeSet::new(),
                    BTreeMap::new(),
                    BTreeMap::new(),
                    true,
                    None,
                    None,
                )
                .lint_generated(lint_generated == Some(true))
                .path_lints(paths)
                .new(inner);
                inner.set_diagnostics_config(config);
            }
            vlie_analysis::all_diagnostics(db.db(), file)
                .iter()
                .filter(|d| d.kind.default_severity() == Severity::Error)
                .count()
        };
        let written = errors("", None, PathLints::default());
        assert!(written > 0, "{path} has no hard error");
        for setting in [None, Some(false), Some(true)] {
            assert_eq!(
                errors("target/generated-sources/", setting, PathLints::default()),
                written,
                "{path} under {setting:?}"
            );
        }
        let off = [
            DiagnosticKind::TypeMismatch,
            DiagnosticKind::KBreakOutsideLoop,
        ]
        .map(|kind| ("test/**", kind, None));
        for paths in [path_lints(&["test/**"], &[]), path_lints(&[], &off)] {
            assert_eq!(errors("", None, paths), written, "{path} by path");
        }
    }
}

const FLOW_WARNINGS: [DiagnosticKind; 7] = [
    DiagnosticKind::UnusedLocalVariable,
    DiagnosticKind::DeadStore,
    DiagnosticKind::KUnusedVariable,
    DiagnosticKind::KVariableNeverRead,
    DiagnosticKind::KAssignedValueIsNeverRead,
    DiagnosticKind::KVariableInitializerIsRedundant,
    DiagnosticKind::KUnreachableCode,
];

/// Only the promoted warning meets the severity threshold. Its check runs as
/// often as it does when enabled at its own level, once per body it
/// inspects, and the other checks stay idle even when they share its solver
/// (REQ-8587).
fn assert_flow_override(kind: DiagnosticKind, enabled_executions: u64) {
    let before = FLOW_WARNINGS.map(check_executions);
    let (_, reported) = run(kind, Setting::Promoted);
    assert_eq!(reported, 1, "{} promoted to error", kind.code());
    for (other, count) in FLOW_WARNINGS.into_iter().zip(before) {
        let expected = if other == kind { enabled_executions } else { 0 };
        assert_eq!(
            check_executions(other) - count,
            expected,
            "{} executions with only {} promoted",
            other.code(),
            kind.code()
        );
    }
}

/// Setting a broad group to a severity turns on its members (including
/// default-off codes), and setting a more specific group to `"off"` drives
/// the execution counters and reported counts of its members to zero
/// (REQ-3915, REQ-6227).
fn assert_disabled_group_runs_zero_times() {
    let all_advisories = DiagnosticGroup::Advisories { language: None };
    let unused = DiagnosticGroup::Tier {
        tier: Tier::Unused,
        language: None,
    };
    let members: Vec<DiagnosticKind> = unused.members().collect();
    assert!(
        !members.is_empty(),
        "the `unused` group has no members, so nothing was tested"
    );
    for kind in members {
        let (on_executions, _) = run(
            kind,
            Setting::Group {
                broad_on: all_advisories,
                narrow_off: None,
            },
        );
        assert!(
            on_executions > 0,
            "{}'s fixture never ran its check with `all-advisories = \"warning\"`",
            kind.code()
        );
        let (off_executions, off_reported) = run(
            kind,
            Setting::Group {
                broad_on: all_advisories,
                narrow_off: Some(unused),
            },
        );
        assert_eq!(
            (off_executions, off_reported),
            (0, 0),
            "{} is in `unused = \"off\"` (overriding `all-advisories = \"warning\"`) but its \
             check ran {off_executions} time(s) and reported {off_reported}",
            kind.code()
        );
    }
}

/// A check runs zero times in the file a path glob turns it off in, and still
/// runs in the other one, for a Java and a Kotlin code (REQ-6227, REQ-7420).
fn assert_path_settings_gate_only_the_files_they_select() {
    let cases = [
        (
            DiagnosticKind::UnusedImport,
            Language::Java,
            ["src/main/A.java", "src/test/B.java"],
            "import helpers.Helper;\n",
        ),
        (
            DiagnosticKind::KNullableTypeMultiple,
            Language::Kotlin,
            ["src/main/A.kt", "src/test/B.kt"],
            "private class C\n\nprivate fun f(a: C??) {}\n",
        ),
    ];
    for (kind, language, paths, text) in cases {
        let level = Some(kind.default_severity());
        for (settings, expected) in [
            (PathLints::default(), [1, 1]),
            (path_lints(&["src/test/**"], &[]), [1, 0]),
            (path_lints(&[], &[("**/test/**", kind, None)]), [1, 0]),
            // An exclusion holds against an entry that names the code, and a
            // later entry against an earlier one.
            (path_lints(&["src/test/**"], &[("**", kind, level)]), [1, 0]),
            (
                path_lints(&[], &[("**", kind, None), ("src/test/**", kind, level)]),
                [0, 1],
            ),
        ] {
            let mut db = TestDb::new();
            // An import is unused only where it resolves.
            db.add_file_at(
                "helpers/Helper.java",
                "package helpers;\n\npublic class Helper {}\n",
                Language::Java,
            );
            let files = paths.map(|path| db.add_file_at(path, text, language).0);
            db.seal_workspace();
            let config = DiagnosticsConfig::builder(
                BTreeSet::new(),
                BTreeSet::new(),
                BTreeMap::new(),
                BTreeMap::new(),
                true,
                None,
                None,
            )
            .path_lints(settings.clone())
            .new(db.db());
            db.db_mut().set_diagnostics_config(config);
            for (file, expected) in files.into_iter().zip(expected) {
                let before = check_executions(kind);
                let reported = vlie_analysis::all_diagnostics(db.db(), file)
                    .iter()
                    .filter(|d| d.kind == kind)
                    .count();
                let ran = check_executions(kind) - before;
                assert_eq!(reported, expected, "{} under {settings:?}", kind.code());
                assert_eq!(ran > 0, expected > 0, "{} ran {ran} times", kind.code());
            }
        }
    }
}

/// Every group with a member turns its checks off by path: the first Java and
/// the first Kotlin code of each, turned on for the whole project, runs zero
/// times where an entry sets the group to `"off"` (REQ-6227, REQ-7420). A
/// group is covered as soon as it holds a code.
fn assert_every_group_turns_off_by_path() {
    let mut covered = 0;
    for group in DiagnosticGroup::all() {
        for language in [Language::Java, Language::Kotlin] {
            let Some(kind) = group.members().find(|kind| kind.language() == language) else {
                continue;
            };
            covered += 1;
            let (executions, ..) = run_placed(kind, Setting::RuleOn, Placement::Written);
            assert!(executions > 0, "{} of `{group}` never ran", kind.code());
            assert_eq!(
                run_placed(kind, Setting::RuleOn, Placement::GroupOff(group)),
                (0, 0, 0),
                "{} is in `{group}`, which is off by path",
                kind.code()
            );
        }
    }
    assert!(covered > 0, "no group has a member, so nothing was tested");
}

#[test]
fn a_configurable_check_that_is_off_runs_zero_times() {
    assert_every_group_turns_off_by_path();
    assert_hard_errors_in_every_placement();
    assert_path_settings_gate_only_the_files_they_select();
    assert_disabled_group_runs_zero_times();
    let (_, reported) = run(DiagnosticKind::UnreachableStatement, Setting::RuleOff);
    assert_eq!(reported, 1, "J20001 is a fixed Java error");

    let configurable: Vec<DiagnosticKind> = DiagnosticKind::ALL
        .iter()
        .copied()
        .filter(|kind| kind.configurable())
        .collect();
    assert!(
        !configurable.is_empty(),
        "the descriptor table has no configurable diagnostic, so nothing was tested"
    );

    for kind in configurable {
        // A javac warning javac keeps off by default runs only once its code
        // is turned on, and its check costs nothing with no configuration.
        let on = if kind.enabled_by_default() {
            Setting::Default
        } else {
            let (executions, reported) = run(kind, Setting::Default);
            assert_eq!(
                (executions, reported),
                (0, 0),
                "{} is off by default but its check ran {executions} time(s) and reported \
                 {reported}",
                kind.code()
            );
            Setting::RuleOn
        };
        let written = run_placed(kind, on, Placement::Written);
        let (executions, of_files, of_compilation) = written;
        let reported = of_files + of_compilation;
        if matches!(
            kind,
            DiagnosticKind::IncompleteClasspath | DiagnosticKind::MissingPlatformLibrary
        ) {
            assert_eq!(
                reported,
                1,
                "{} enabled configuration advisory",
                kind.code()
            );
        }
        if FLOW_WARNINGS.contains(&kind) {
            assert_eq!(reported, 1, "{} enabled in isolation", kind.code());
            assert_flow_override(kind, executions);
        }
        assert!(
            executions > 0,
            "{}'s fixture never ran its check with the diagnostic on, so a zero below proves nothing",
            kind.code()
        );

        let (executions, reported) = run(kind, Setting::RuleOff);
        assert_eq!(
            (executions, reported),
            (0, 0),
            "{} was turned off but its check ran {executions} time(s) and reported {reported}",
            kind.code()
        );

        // Off by path in every file: the check doesn't run, a check of the
        // whole compilation included, because no file has it on.
        for placement in [Placement::Excluded, Placement::OverriddenOff] {
            assert_eq!(
                run_placed(kind, on, placement),
                (0, 0, 0),
                "{} is off by path ({placement:?})",
                kind.code()
            );
        }

        // Generated source: the check doesn't run and reports nothing unless
        // `[lint].generated` is on, and then it runs as in hand-written source,
        // even where the setting is explicit.
        // A diagnostic of the whole compilation, or of a class file, has no
        // source file to be generated, so its check is the same wherever the
        // fixture lies.
        let compilation_wide = of_compilation > 0 || compilation_wide_check(kind);
        // `on` is one of the two.
        for setting in [Setting::Default, Setting::RuleOn] {
            let as_written = compilation_wide.then(|| {
                if setting == on {
                    written
                } else {
                    run_placed(kind, setting, Placement::Written)
                }
            });
            for placement in [Placement::Generated, Placement::GeneratedOff] {
                if let Some((executions, file, compilation)) = as_written {
                    // A code a capture can carry is also checked once in each
                    // file, for the entries positioned in it, which a
                    // generated file turns off.
                    let in_files = if CAPTURED_KINDS.contains(&kind) {
                        fixture(kind).len() as u64
                    } else {
                        0
                    };
                    assert_eq!(
                        run_placed(kind, setting, placement),
                        (executions.saturating_sub(in_files), file, compilation),
                        "{}: {placement:?} under {setting:?} changes a diagnostic with no file",
                        kind.code()
                    );
                    continue;
                }
                let (executions, reported, _) = run_placed(kind, setting, placement);
                assert_eq!(
                    (executions, reported),
                    (0, 0),
                    "{} in generated source ({placement:?}, {setting:?}) ran {executions} time(s) \
                     and reported {reported}",
                    kind.code()
                );
            }
        }
        assert_eq!(
            run_placed(kind, on, Placement::GeneratedOn),
            written,
            "{} in generated source with `[lint].generated` on runs as it does in written source",
            kind.code()
        );

        if kind.default_severity() > Severity::Error {
            let (executions, reported) = run(kind, Setting::ErrorsOnly);
            assert_eq!(
                (executions, reported),
                (0, 0),
                "{} is below --min-severity error but its check ran {executions} time(s) \
                 and reported {reported}",
                kind.code()
            );
        }
    }
}
