//! tests: K01063 declaration-after-fault
fun f() {
    try { }
//~^ K01063 bare-try
}

fun after() { val x: Int = "" }
//~^ K08001
