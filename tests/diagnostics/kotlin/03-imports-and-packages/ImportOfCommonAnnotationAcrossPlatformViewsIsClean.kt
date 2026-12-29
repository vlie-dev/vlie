//! expect: none
// ===== file: commonMain/Language.kt =====
// MODULE: commonMain
package org.intellij.lang.annotations

@Target(AnnotationTarget.VALUE_PARAMETER)
expect annotation class Language(
    val value: String,
    val prefix: String = "",
    val suffix: String = "",
)
// ===== file: jvmMain/LanguageJvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package org.intellij.lang.annotations

@Target(AnnotationTarget.VALUE_PARAMETER)
actual annotation class Language(
    actual val value: String,
    actual val prefix: String,
    actual val suffix: String,
)
// ===== file: commonMain/Use.kt =====
// MODULE: commonMain
package p

import org.intellij.lang.annotations.Language

fun text(@Language("JSON") input: String): String = input
