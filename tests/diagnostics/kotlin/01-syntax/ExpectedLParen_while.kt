fun f(c: Boolean) {
    while c { }
//~^ K01007 while
//~^^ K06007
}

fun after() { val x: Int = "" }
//~^ K08001
