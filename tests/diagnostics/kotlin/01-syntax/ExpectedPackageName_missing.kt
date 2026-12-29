//! tests: K01015 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=8dbc25957ab6c80e SYNTAX@3:8 INITIALIZER_TYPE_MISMATCH@6:26
package
//~^ K01015 missing

fun after() { val x: Int = "" }
//~^ K08001
