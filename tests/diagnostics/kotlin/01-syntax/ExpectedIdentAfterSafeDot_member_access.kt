//! tests: K01062 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=19c5aa861b4e4ced SYNTAX@4:8 INITIALIZER_TYPE_MISMATCH@8:26
fun f(a: String?) {
    a?.
//~^ K01062 member-access
}

fun after() { val x: Int = "" }
//~^ K08001
