fun f(c: Boolean) {
    while (c { }
//~^ K06007
//~^^ K01001 while-condition
}

fun after() { val x: Int = "" }
//~^ K08001
//~^^ K01003
