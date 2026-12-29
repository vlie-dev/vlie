fun f(a: List<Int>) {
    for (x in a { }
//~^ K06007
//~^^ K01001 for-header
}

fun after() { val x: Int = "" }
//~^ K08001
//~^^ K01003
