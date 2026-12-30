//! verdict: kotlinc 2.5.0 reject h=cb932176f19fd09d SYNTAX@2:5 SYNTAX@2:11 SYNTAX@2:17 SYNTAX@2:20 SYNTAX@2:21 SYNTAX@2:23 SYNTAX@2:25 INITIALIZER_TYPE_MISMATCH@5:26
val (Int) twice get() = 1
//~^ K01004 property-receiver

fun after() { val x: Int = "" }
//~^ K08001
