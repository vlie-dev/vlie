fun f(a: Int) {
    when (a) else -> 1
//~^ K01006 when-body
//~^^ K01003
//~^^^ K01073
}

fun after() { val x: Int = "" }
//~^ K08001
