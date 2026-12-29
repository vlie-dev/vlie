//! tests: K01002 declaration-after-fault
fun f(a: List<Int>) {
    val [b, c = a
//~^ K02025
//~^^ K01002 destructuring
}

fun after() { val x: Int = "" }
//~^ K08001
