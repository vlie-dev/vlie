//! tests: K01017 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=60feb232a96bdb7c SYNTAX@4:26 INITIALIZER_TYPE_MISMATCH@8:26
class A {
    constructor(a: Int) : {}
//~^ K01017 missing
}

fun after() { val x: Int = "" }
//~^ K08001
