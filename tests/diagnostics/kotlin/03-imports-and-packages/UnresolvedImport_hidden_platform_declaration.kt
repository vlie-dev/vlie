//! verdict: kotlinc 2.4.20 reject h=95271e6b19bb79df UNRESOLVED_IMPORT@11:8
// ===== file: platformMain/PlatformOnly.kt =====
// MODULE: platformMain ->
package sample.annotations

annotation class PlatformOnly
// ===== file: commonMain/UseHidden.kt =====
// MODULE: commonMain ->
package p

import sample.annotations.PlatformOnly
//~^ K03001 hidden-platform-declaration

fun ok(): Int = 1
