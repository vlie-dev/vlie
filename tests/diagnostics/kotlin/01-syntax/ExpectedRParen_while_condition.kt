//! verdict: kotlinc 2.4.20 reject h=3ce5ff3f6082261f UNRESOLVED_REFERENCE@3:12 SYNTAX@3:17 SYNTAX@6:1 INITIALIZER_TYPE_MISMATCH@8:26
fun f(c: Boolean) {
    while (c { }
//~^ K06007
//~^^ K01001 while-condition
}

fun after() { val x: Int = "" }
//~^ K08001
//~^^ K01003
