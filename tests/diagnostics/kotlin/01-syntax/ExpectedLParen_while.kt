//! verdict: kotlinc 2.4.20 reject h=78f24f00342fe70e SYNTAX@3:10 UNRESOLVED_REFERENCE@3:11 INITIALIZER_TYPE_MISMATCH@8:26
fun f(c: Boolean) {
    while c { }
//~^ K01007 while
//~^^ K06007
}

fun after() { val x: Int = "" }
//~^ K08001
