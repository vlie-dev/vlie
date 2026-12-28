// ===== file: nonJvmMain/NonJvmAnnotation.kt =====
// MODULE: nonJvmMain ->
package org.intellij.lang.annotations

annotation class NonJvmOnly
// ===== file: commonMain/UseMissing.kt =====
// MODULE: commonMain ->
package p

import org.intellij.lang.annotations.MissingAnnotation
//~^ K03001 missing-declaration
import org.intellij.lang.annotations.NonJvmOnly
//~^ K03001 hidden-platform-declaration

fun ok(): Int = 1
