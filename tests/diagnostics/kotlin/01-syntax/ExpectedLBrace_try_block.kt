//! verdict: kotlinc 2.4.20 reject h=25e1ed243ba43ee9 SYNTAX@3:9 UNRESOLVED_REFERENCE@3:11 SYNTAX@5:2 INITIALIZER_TYPE_MISMATCH@7:26 SYNTAX@7:32
fun f() {
    try 1 finally {}
//~^ K01006 try-block
}

fun after() { val x: Int = "" }
//~^ K08001
