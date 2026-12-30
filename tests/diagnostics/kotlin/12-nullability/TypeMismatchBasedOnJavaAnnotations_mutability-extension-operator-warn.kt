//! tests: K12013 mutability-extension-operator-warn
//! tests: K12013 mutability-type-mismatch-warn
//! tests: K12015 mutability-member-warn
//! tests: K12015 mutability-nonnull-assert-warn
//! tests: K12015 mutability-operator-warn
//! tests: K12015 mutability-safe-call-warn
//! tests: K12015 mutability-smart-cast-warn
//! language-version: 2.4
//! verdict: kotlinc 2.5.0 accept h=c747f59e6ee7bfa4 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@54:5 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@55:5 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@56:5 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@57:5 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@58:5 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@59:5 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@60:5 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@63:9 TYPE_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@65:17 RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@81:5
//! tests: K12015 mutability-readonly-near-miss
//! tests: K12015 suppressed-by-kotlinc-name
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jetbrains/annotations/Unmodifiable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Unmodifiable {}

// ===== file: org/jetbrains/annotations/UnmodifiableView.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.FIELD, ElementType.PARAMETER, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface UnmodifiableView {}

// ===== file: a/CollectionsApi.java =====
package a;

import java.util.Collections;
import java.util.List;
import java.util.Map;
import org.jetbrains.annotations.Unmodifiable;
import org.jetbrains.annotations.UnmodifiableView;

public class CollectionsApi {
    public @Unmodifiable List<String> list() { return Collections.emptyList(); }
    public @UnmodifiableView Map<String, String> map() { return Collections.emptyMap(); }
}

// ===== file: usage.kt =====
import a.CollectionsApi

fun takeMutable(xs: MutableList<String>) {}
fun takeReadOnly(xs: List<String>) {}

fun mutabilityWarn(api: CollectionsApi) {
    api.list().add("x") //~ K12015 mutability-member-warn
    api.list().clear() //~ K12015 mutability-member-warn
    api.map().put("k", "v") //~ K12015 mutability-member-warn
    api.list() += "x" //~ K12013 mutability-extension-operator-warn
    api.list()[0] = "x" //~ K12015 mutability-operator-warn
    api.list()!!.add("x") //~ K12015 mutability-nonnull-assert-warn
    api.list()?.add("x") //~ K12015 mutability-safe-call-warn
    val xs = api.list()
    if (xs != null) {
        xs.add("x") //~ K12015 mutability-smart-cast-warn
    }
    takeMutable(api.list()) //~ K12013 mutability-type-mismatch-warn

    val sz = api.list().size
    val first: String? = api.list().get(0)
    val rev = api.list().asReversed()
    val s = api.list().toString()
    takeReadOnly(api.list())
    println(sz + (first?.length ?: 0) + rev.size + s.length)
}

@Suppress("RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS")
fun suppressedMutability(api: CollectionsApi) {
    api.list().add("x")
}

fun unsuppressedMutabilitySibling(api: CollectionsApi) {
    api.list().add("x") //~ K12015
}
