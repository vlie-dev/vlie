//! verdict: kotlinc 2.4.20 reject h=6b00d9fe1b0d8da8 SYNTAX@2:13 INITIALIZER_TYPE_MISMATCH@5:26
fun f(a: Int { }
//~^ K01001 parameter-list

fun after() { val x: Int = "" }
//~^ K08001
