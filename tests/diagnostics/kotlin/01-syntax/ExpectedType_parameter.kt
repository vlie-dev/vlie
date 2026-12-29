//! verdict: kotlinc 2.4.20 reject h=b31203413a2e55b7 SYNTAX@2:10 SYNTAX@2:10 INITIALIZER_TYPE_MISMATCH@5:26
fun f(a: ) {}
//~^ K01010 parameter

fun after() { val x: Int = "" }
//~^ K08001
