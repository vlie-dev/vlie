//! verdict: kotlinc 2.4.20 reject h=2b3e342aae8c12ac SYNTAX@3:7 UNRESOLVED_REFERENCE@3:8 INITIALIZER_TYPE_MISMATCH@8:26
fun f(c: Boolean) {
    if c { }
//~^ K01007 if
//~^^ K06007
}

fun after() { val x: Int = "" }
//~^ K08001
