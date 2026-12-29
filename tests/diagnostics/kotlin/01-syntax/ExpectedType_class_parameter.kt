//! tests: K01010 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=4dbc83814466eca3 SYNTAX@3:16 SYNTAX@3:16 INITIALIZER_TYPE_MISMATCH@6:26
class A(val a: )
//~^ K01010 class-parameter

fun after() { val x: Int = "" }
//~^ K08001
