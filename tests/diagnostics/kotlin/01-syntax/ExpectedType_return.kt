//! verdict: kotlinc 2.4.20 reject h=5bbf2b6851403778 SYNTAX@2:10 SYNTAX@2:10 INITIALIZER_TYPE_MISMATCH@5:26
fun f(): = 1
//~^ K01010 return

fun after() { val x: Int = "" }
//~^ K08001
