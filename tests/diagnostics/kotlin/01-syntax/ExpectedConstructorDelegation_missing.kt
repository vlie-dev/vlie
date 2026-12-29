//! tests: K01017 declaration-after-fault
class A {
    constructor(a: Int) : {}
//~^ K01017 missing
}

fun after() { val x: Int = "" }
//~^ K08001
