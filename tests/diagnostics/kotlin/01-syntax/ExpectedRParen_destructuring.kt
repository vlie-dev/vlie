//! verdict: kotlinc 2.4.20 reject h=d112e2017a618393 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@3:5 UNSUPPORTED_FEATURE@3:15 SYNTAX@3:18 INITIALIZER_TYPE_MISMATCH@8:26
fun f(p: Pair<Int, Int>) {
    val (a, b = p
//~^ K02025
//~^^ K01001 destructuring
}

fun after() { val x: Int = "" }
//~^ K08001
