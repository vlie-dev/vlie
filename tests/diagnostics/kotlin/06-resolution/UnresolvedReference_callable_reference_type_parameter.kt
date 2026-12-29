//! verdict: kotlinc 2.4.20 accept h=b8c79fdf96690744
//! tests: K06004 callable-reference-type-parameter
//! expect: none
interface HasBar { fun bar(): String }

fun <T : HasBar> boundReference(value: T) = value::bar
