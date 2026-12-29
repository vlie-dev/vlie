//! verdict: kotlinc 2.4.20 reject h=f8be49780cb72266 SYNTAX@3:13 SYNTAX@3:14 INITIALIZER_TYPE_MISMATCH@9:26
fun f(a: Int) {
    when (a) else -> 1
//~^ K01006 when-body
//~^^ K01003
//~^^^ K01073
}

fun after() { val x: Int = "" }
//~^ K08001
