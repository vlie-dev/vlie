//! verdict: kotlinc 2.4.20 reject h=e8235935f48a59a8 SYNTAX@3:16 SYNTAX@3:16 INITIALIZER_TYPE_MISMATCH@6:26
var a: Int = 1
    set(value: ) { }
//~^ K01010 setter-parameter

fun after() { val x: Int = "" }
//~^ K08001
