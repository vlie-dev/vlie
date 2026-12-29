//! verdict: kotlinc 2.4.20 reject h=6104a636e5b3bd55 SYNTAX@3:32 SYNTAX@3:33 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    try {} catch (e: Exception) 1
//~^ K01006 catch-body
}

fun after() { val x: Int = "" }
//~^ K08001
