//! verdict: kotlinc 2.4.20 reject h=3dd139c71ee2e954 SYNTAX@3:20 INITIALIZER_TYPE_MISMATCH@7:26
fun f(c: Boolean) {
    do { } while (c
//~^ K01001 do-while-condition
}

fun after() { val x: Int = "" }
//~^ K08001
