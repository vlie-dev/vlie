//! tests: K01008 declaration-after-fault
class A<T {}
//~^ K01008 type-parameters

fun after() { val x: Int = "" }
//~^ K08001
