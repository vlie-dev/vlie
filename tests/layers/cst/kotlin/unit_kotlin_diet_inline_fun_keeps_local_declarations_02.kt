//! cst: both
inline fun h(): Int {
    var a = 1
    val d by lazy { 1 }
    val e = d
    return a + e
}
fun g() {}
