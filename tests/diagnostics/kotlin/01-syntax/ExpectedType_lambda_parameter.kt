//! verdict: kotlinc 2.4.20 reject h=2be7556473176c93 SYNTAX@2:29 SYNTAX@2:29 INITIALIZER_TYPE_MISMATCH@5:26
val f: (Int) -> Unit = { x: -> }
//~^ K01010 lambda-parameter

fun after() { val x: Int = "" }
//~^ K08001
