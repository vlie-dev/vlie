//! tests: K01012 declaration-after-fault
//! verdict: kotlinc 2.4.20 reject h=26b9f9aefd7c67b6 UNRESOLVED_REFERENCE@5:11 SYNTAX@5:19 SYNTAX@5:20 INITIALIZER_TYPE_MISMATCH@12:26
fun f(a: Int) {
    when (a) {
        1 println()
//~^ K06004
//~^^ K01070
//~^^^ K01012 condition
    }
}

fun after() { val x: Int = "" }
//~^ K08001
