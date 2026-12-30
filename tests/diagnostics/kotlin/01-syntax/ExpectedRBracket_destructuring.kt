//! tests: K01002 declaration-after-fault
//! verdict: kotlinc 2.5.0 reject h=d37ec94f853fb3da SYNTAX@4:14 INITIALIZER_TYPE_MISMATCH@9:26
fun f(a: List<Int>) {
    val [b, c = a
//~^ K02025
//~^^ K01002 destructuring
}

fun after() { val x: Int = "" }
//~^ K08001
