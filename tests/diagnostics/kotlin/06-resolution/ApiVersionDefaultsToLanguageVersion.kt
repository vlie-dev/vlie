//! verdict: kotlinc 2.4.21 reject h=683786d12eb6e907 UNRESOLVED_REFERENCE@3:39
//! language-version: 2.0
fun check(xs: IntArray): Boolean = xs.isSorted() //~ K06004
