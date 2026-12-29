//! verdict: kotlinc 2.4.20 reject h=ed966087434f38a5 EXPRESSION_EXPECTED@3:5 SYNTAX@3:17 UNRESOLVED_REFERENCE@3:18 SYNTAX@3:19 INITIALIZER_TYPE_MISMATCH@7:26
fun f(c: Boolean) {
    do { } while c
//~^ K01007 do-while
}

fun after() { val x: Int = "" }
//~^ K08001
