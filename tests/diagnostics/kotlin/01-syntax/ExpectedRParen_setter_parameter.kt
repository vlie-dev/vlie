//! verdict: kotlinc 2.4.20 reject h=8edf12e79f4fda74 WRONG_MODIFIER_TARGET@3:9 SYNTAX@3:14 SYNTAX@3:14 INITIALIZER_TYPE_MISMATCH@6:26
var a: Int = 1
    set(value { }
//~^ K01001 setter-parameter

fun after() { val x: Int = "" }
//~^ K08001
