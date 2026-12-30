//! expect: none
//! tests: K01002 closed-annotation-lists
//! verdict: kotlinc 2.5.0 accept h=5329ea011f77fe94
@file:[Suppress("x")]

@[Suppress("y")]
fun f() {}
