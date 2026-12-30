//! verdict: kotlinc 2.4.20 reject h=346c0ad07237f518 UNRESOLVED_REFERENCE@6:18
//! options: -Xcontext-sensitive-resolution
//! tests: K06016 unknown-subject
fun choose(): Int {
    val A = 1
    return when (missing()) { //~ K06004
        A -> 1
        else -> 0
    }
}
