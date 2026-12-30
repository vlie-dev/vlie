//! verdict: kotlinc 2.4.21 reject h=ba3a437609182b76 UNRESOLVED_REFERENCE@6:21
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
