//! verdict: kotlinc 2.4.20 accept h=5c8da3591831ba3b
//! tests: K02003 suspend-nested-fun-type
//! expect: none
typealias Runner = (suspend () -> Unit) -> Unit
typealias Named = (value: Int) -> Unit
