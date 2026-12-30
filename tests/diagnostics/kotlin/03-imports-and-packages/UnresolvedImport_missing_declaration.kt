//! verdict: kotlinc 2.4.20 reject h=29c16de72e4cdb9f UNRESOLVED_IMPORT@11:8
// ===== file: platformMain/PlatformOnly.kt =====
// MODULE: platformMain ->
package sample.annotations

annotation class PlatformOnly
// ===== file: commonMain/UseMissing.kt =====
// MODULE: commonMain ->
package p

import sample.annotations.MissingAnnotation
//~^ K03001 missing-declaration

fun ok(): Int = 1
