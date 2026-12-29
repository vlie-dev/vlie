//! tests: K01060 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=cbfc8530a4074892 MUST_BE_INITIALIZED@3:1 SYNTAX@3:12 SYNTAX@3:25 FUNCTION_DECLARATION_WITH_NO_NAME@3:25 INITIALIZER_TYPE_MISMATCH@6:26
val f: Int () -> Unit = {}
//~^ K01060 property-type

fun after() { val x: Int = "" }
//~^ K08001
