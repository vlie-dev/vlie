//! verdict: kotlinc 2.4.20 reject h=d20f5f032f7268c0 UNRESOLVED_REFERENCE@3:9 SYNTAX@3:14 SYNTAX@6:1 INITIALIZER_TYPE_MISMATCH@8:26
fun f(c: Boolean) {
    if (c { }
//~^ K06007
//~^^ K01001 if-condition
}

fun after() { val x: Int = "" }
//~^ K08001
