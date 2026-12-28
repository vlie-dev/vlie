//! verdict: kotlinc 2.4.20 reject h=4d29f8b6c31bc7bf UNRESOLVED_REFERENCE@32:8
//! options: -Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:strict
//! tests: K12015 mutability-strict-gate
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: org/jetbrains/annotations/Unmodifiable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Unmodifiable {}

// ===== file: a/CollectionsApi.java =====
package a;

import java.util.Collections;
import java.util.List;
import org.jetbrains.annotations.Unmodifiable;

public class CollectionsApi {
    public @Unmodifiable List<String> list() { return Collections.emptyList(); }
}

// ===== file: usage.kt =====
import a.CollectionsApi

fun mutabilityStrict(api: CollectionsApi) {
    val xs = api.list()!!
    xs.add("x") //~ K06004
}
