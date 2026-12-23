//! verdict: kotlinc 2.4.20 reject h=912a1cd8b53fcef4 UNRESOLVED_REFERENCE@13:21
// ===== file: c/Jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package c

fun onlyJvm(): Int = 1

fun platform(): Int = onlyJvm()
// ===== file: c/Common.kt =====
// MODULE: commonMain ->
// A common source set sees nothing a source set that refines it declares.
package c

fun common(): Int = onlyJvm() //~ K06004 platform-only-function
