//! tests: K01018 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=5c0dd6803b36b655 SYNTAX@3:13 SYNTAX@6:1 SYNTAX@6:1 INITIALIZER_TYPE_MISMATCH@6:26
typealias A Int
//~^ K01018 typealias-missing

fun after() { val x: Int = "" }
//~^ K08001
