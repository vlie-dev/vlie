//! language-version: 2.1
//! kotlin-compiler: 2.1.21
//! tests: K19003 return-in-default
//! verdict: kotlinc 2.1.21 reject h=fb4d314778ed9a35 RETURN_NOT_ALLOWED@12:21
// This compiler reports a `return` that a default value makes itself, and not
// one in a lambda that an inline function runs.
fun inlined(x: Int = run { return }) {}
fun scoped(x: Int = 1.let { return }) {}
fun nested(x: Int = run { run { return } }) {}
class Constructed(val x: Int = run { return })

fun direct(x: Int = return) {} //~ K19003 return-in-default
