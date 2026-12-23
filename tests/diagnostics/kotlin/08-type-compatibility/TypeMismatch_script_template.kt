// ===== file: shout.kts =====
fun shout() {
    val c: Char = "x${1}" //~ K08001 script-template
}
