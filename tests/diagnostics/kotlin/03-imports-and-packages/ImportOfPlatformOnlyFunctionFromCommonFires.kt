//! verdict: kotlinc 2.4.20 reject h=26da55ea8c176de1 UNRESOLVED_IMPORT@19:10
// ===== file: p/Jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

class Sheet

fun Sheet.onlyJvm(): Int = 1
// ===== file: p/Common.kt =====
// MODULE: commonMain ->
package p

class Shared
// ===== file: q/Common.kt =====
// MODULE: commonMain ->
// A common source set can't import an extension only a source set that
// refines it declares.
package q

import p.onlyJvm //~ K03001 platform-only-function
