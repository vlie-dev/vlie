//! verdict: kotlinc 2.4.20 reject h=19698edc46de5702 SYNTAX@2:10 INITIALIZER_TYPE_MISMATCH@5:26
interface {}
//~^ K01013 interface

fun after() { val x: Int = "" }
//~^ K08001
