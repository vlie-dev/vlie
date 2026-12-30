//! verdict: kotlinc 2.4.20 reject h=7ef38e1eedb94a22 UNRESOLVED_REFERENCE@3:39
//! language-version: 2.0
fun check(xs: IntArray): Boolean = xs.isSorted() //~ K06004
