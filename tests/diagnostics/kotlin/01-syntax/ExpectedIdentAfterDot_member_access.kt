//! tests: K01061 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=1d4931e1c6000ef7 SYNTAX@4:7 INITIALIZER_TYPE_MISMATCH@8:26
fun f(a: String) {
    a.
//~^ K01061 member-access
}

fun after() { val x: Int = "" }
//~^ K08001
