//! verdict: kotlinc 2.4.20 reject h=2aa458b7241be194 SYNTAX@3:13 SYNTAX@3:13 INITIALIZER_TYPE_MISMATCH@7:26
fun f(a: List<Int>) {
    for (x: in a) {}
//~^ K01010 loop-variable
}

fun after() { val x: Int = "" }
//~^ K08001
