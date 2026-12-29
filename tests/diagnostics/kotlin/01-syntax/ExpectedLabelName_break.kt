//! tests: K01019 declaration-after-fault
fun f() {
    while (true) { break@ }
//~^ K01019 break
}

fun after() { val x: Int = "" }
//~^ K08001
