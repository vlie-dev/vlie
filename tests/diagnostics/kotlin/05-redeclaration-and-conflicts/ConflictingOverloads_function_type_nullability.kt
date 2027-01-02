//! verdict: kotlinc 2.5.0 reject h=692f4ef035afc703 CONFLICTING_OVERLOADS@6:1 CONFLICTING_OVERLOADS@8:1
//! tests: K05003 function-type-nullability
fun result(x: () -> Int?) {}
fun result(x: (() -> Int)?) {}

fun whole(x: (() -> Int)?) {}
 // ^^^^^ K05003
fun whole(y: (() -> Int)?) {}
 // ^^^^^ K05003
