//! expect: none
//! tests: K01002 closed-annotation-lists
//! verdict: kotlinc 2.4.20 accept h=5329ea011f77fe94
@file:[Suppress("x")]

@[Suppress("y")]
fun f() {}
