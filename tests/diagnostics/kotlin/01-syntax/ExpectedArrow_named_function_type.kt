//! tests: K01005 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=35e427909685dab8 MUST_BE_INITIALIZED@3:1 SYNTAX@3:17 UNRESOLVED_REFERENCE@3:19 SYNTAX@3:23 INITIALIZER_TYPE_MISMATCH@6:26
val f: (a: Int) = TODO()
//~^ K01005 named-function-type

fun after() { val x: Int = "" }
//~^ K08001
