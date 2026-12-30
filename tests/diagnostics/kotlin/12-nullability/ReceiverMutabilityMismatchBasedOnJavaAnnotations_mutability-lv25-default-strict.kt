//! tests: K12013 mutability-lv25-default-strict
//! tests: K12015 mutability-lv25-default-strict
//! verdict: kotlinc 2.5.0 reject h=e64e4a4727298b32 UNRESOLVED_REFERENCE@46:16 UNRESOLVED_REFERENCE@47:15 ARGUMENT_TYPE_MISMATCH@48:17
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jetbrains/annotations/Unmodifiable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Unmodifiable {}

// ===== file: org/jetbrains/annotations/UnmodifiableView.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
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

fun readOnlyByDefault(api: CollectionsApi) {
    api.list().add("x") //~ K06004
    api.map().put("k", "v") //~ K06004
    takeMutable(api.list()) //~ K11003

    takeReadOnly(api.list())
    println(api.list()!!.size + api.map()!!.size)
}
