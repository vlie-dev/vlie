//! verdict: kotlinc 2.4.20 reject h=c5d6de642eb8616d SYNTAX@3:13 SYNTAX@3:14 INITIALIZER_TYPE_MISMATCH@9:26
fun f(a: Int) {
    when (a) else -> 1
//~^ K01006 when-body
//~^^ K01021
//~^^^ K01073
}

fun after() { val x: Int = "" }
//~^ K08001
