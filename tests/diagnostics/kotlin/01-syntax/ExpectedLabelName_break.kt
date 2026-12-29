//! tests: K01019 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=9ee364a3bdec5f5a SYNTAX@4:25 INITIALIZER_TYPE_MISMATCH@8:26
fun f() {
    while (true) { break@ }
//~^ K01019 break
}

fun after() { val x: Int = "" }
//~^ K08001
