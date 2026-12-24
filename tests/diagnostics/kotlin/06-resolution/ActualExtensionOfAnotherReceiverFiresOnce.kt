//! verdict: kotlinc 2.4.20 reject h=104d239db2bd357f UNRESOLVED_REFERENCE_WRONG_RECEIVER@18:38
// ===== file: x/Pad.kt =====
// MODULE: commonMain ->
package x

class Sheet
class Other

expect fun Sheet.pad(n: Int): Int
// ===== file: x/Pad.jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
// The actual stands for its expect, so one extension of the name is in scope.
package x

actual fun Sheet.pad(n: Int): Int = n

fun fits(sheet: Sheet): Int = sheet.pad(1)

fun wrong(other: Other): Int = other.pad(1) //~ K06011 actual-of-another-receiver
