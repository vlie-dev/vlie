//! verdict: kotlinc 2.4.20 reject h=ab9986718fc3a15d SYNTAX@2:18 INITIALIZER_TYPE_MISMATCH@6:26
@[Deprecated("x")
//~^ K01002 annotation-list
fun f() {}

fun after() { val x: Int = "" }
//~^ K08001
