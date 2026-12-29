fun f(c: Boolean) {
    if c { }
//~^ K01007 if
//~^^ K06007
}

fun after() { val x: Int = "" }
//~^ K08001
