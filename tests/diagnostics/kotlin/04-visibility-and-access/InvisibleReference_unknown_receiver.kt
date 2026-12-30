//! tests: K04002 unknown-receiver
//! verdict: kotlinc 2.4.20 reject h=c6a74f83a6d23939 UNRESOLVED_REFERENCE@14:18
// ===== file: p/Sheet.kt =====
package p

class Sheet

private fun Sheet.hidden(): Int = 1
// ===== file: p/Use.kt =====
// A receiver of no known type takes no hidden extension: only its own
// unresolved name is reported.
package p

fun use(): Int = missing().hidden() //~ K06004 unresolved-receiver
