//! verdict: kotlinc 2.4.20 reject h=dcef0adfc780b723 SYNTAX@2:16 SYNTAX@2:16 INITIALIZER_TYPE_MISMATCH@5:26
val f = fun(): = 1
//~^ K01010 anonymous-function-return

fun after() { val x: Int = "" }
//~^ K08001
