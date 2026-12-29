fun f(a: List<Int>) {
    for x in a { }
//~^ K01007 for
//~^^ K06004
//~^^^ K06004
//~^^^^ K06007
}

fun after() { val x: Int = "" }
//~^ K08001
