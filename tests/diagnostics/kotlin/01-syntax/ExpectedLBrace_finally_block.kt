//! tests: K01006 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=cdbe2f88a3380c1a SYNTAX@4:20 INITIALIZER_TYPE_MISMATCH@8:26 SYNTAX@8:32
fun f() {
    try {} finally 1
//~^ K01006 finally-block
}

fun after() { val x: Int = "" }
//~^ K08001
