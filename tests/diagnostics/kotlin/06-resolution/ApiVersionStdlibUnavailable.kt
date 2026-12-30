//! verdict: kotlinc 2.4.20 reject h=14748ed112344cd5 UNRESOLVED_REFERENCE@6:21
//! language-version: 2.2
//! api-version: 2.0
@OptIn(ExperimentalStdlibApi::class)
fun check(x: Any, xs: IntArray): Boolean {
    val sorted = xs.isSorted() //~ K06004
    val bytes = "0a".hexToByteArray()
    return when (x) {
        is String if x.isNotEmpty() -> sorted
        else -> bytes.isNotEmpty()
    }
}
