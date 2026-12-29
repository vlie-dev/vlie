//! tests: K01011 declaration-after-fault
fun f() {
    do { } (true)
//~^ K01011 do-body
}

fun after() { val x: Int = "" }
//~^ K08001
