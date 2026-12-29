//! verdict: kotlinc 2.4.20 reject h=916196af3576a287 INITIALIZER_TYPE_MISMATCH@4:17
// ===== file: shout.kts =====
fun shout() {
    val c: Char = "x${1}" //~ K08001 script-template
}
