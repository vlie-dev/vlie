fun f(c: Boolean) {
    if (c { }
//~^ K06007
//~^^ K01001 if-condition
}

fun after() { val x: Int = "" }
//~^ K08001
