//! tests: K01063 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=5c174b70779d4578 SYNTAX@4:12 INITIALIZER_TYPE_MISMATCH@8:26
fun f() {
    try { }
//~^ K01063 bare-try
}

fun after() { val x: Int = "" }
//~^ K08001
