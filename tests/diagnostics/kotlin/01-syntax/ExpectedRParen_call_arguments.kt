//! tests: K01001 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=fce40cf0544937cd SYNTAX@5:8 INITIALIZER_TYPE_MISMATCH@9:26
fun g(a: Int) {}
fun f() {
    g(1
//~^ K01001 call-arguments
}

fun after() { val x: Int = "" }
//~^ K08001
