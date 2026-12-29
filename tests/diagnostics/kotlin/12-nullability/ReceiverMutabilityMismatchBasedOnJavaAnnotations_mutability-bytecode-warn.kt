//! tests: K12015 mutability-bytecode-warn
//! verdict: kotlinc 2.4.20 accept h=255fb1d5f6969eec RECEIVER_MUTABILITY_MISMATCH_BASED_ON_JAVA_ANNOTATIONS@31:5
// SPDX-FileCopyrightText: 2026 Vlie Development Team
// SPDX-License-Identifier: Apache-2.0

// ===== file: classpath/lib/org/jetbrains/annotations/Unmodifiable.java =====
package org.jetbrains.annotations;

import java.lang.annotation.*;

@Target({ElementType.METHOD, ElementType.TYPE_USE})
@Retention(RetentionPolicy.RUNTIME)
public @interface Unmodifiable {}

// ===== file: classpath/lib/a/BinCollections.java =====
package a;

import java.util.Collections;
import java.util.List;
import org.jetbrains.annotations.Unmodifiable;

public class BinCollections {
    @Unmodifiable
    public List<String> list() { return Collections.emptyList(); }
}

// ===== file: usage.kt =====
import a.BinCollections

fun bytecodeMutabilityWarn(api: BinCollections) {
    api.list().add("x") //~ K12015 mutability-bytecode-warn
}
