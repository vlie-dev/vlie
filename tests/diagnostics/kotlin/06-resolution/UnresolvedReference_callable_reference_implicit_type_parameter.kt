//! verdict: kotlinc 2.4.20 accept h=ae69e1e74092682d
//! tests: K06004 callable-reference-implicit-type-parameter
//! expect: none
interface HasBar { fun bar(): String }

fun <T : HasBar> T.reference() = ::bar
