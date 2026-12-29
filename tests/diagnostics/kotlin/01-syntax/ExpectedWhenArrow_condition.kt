//! tests: K01012 declaration-after-fault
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
