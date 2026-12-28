//! verdict: kotlinc 2.4.20 accept h=2706eaed2480d96c
//! expect: none
//! options: -Xnullability-annotations=@org.jetbrains.annotations.Unmodifiable:ignore
//! tests: K12015 mutability-ignore-gate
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

fun mutabilityDefaultIgnore(api: CollectionsApi) {
    api.list()!!.add("x")
}
