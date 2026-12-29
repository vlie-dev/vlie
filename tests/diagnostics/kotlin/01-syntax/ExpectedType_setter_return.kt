//! verdict: kotlinc 2.4.20 reject h=2fd0d6439d63a293 SYNTAX@3:17 SYNTAX@3:17 WRONG_SETTER_RETURN_TYPE@3:17 INITIALIZER_TYPE_MISMATCH@6:26
var a: Int = 1
    set(value): = Unit
//~^ K01010 setter-return

fun after() { val x: Int = "" }
//~^ K08001
