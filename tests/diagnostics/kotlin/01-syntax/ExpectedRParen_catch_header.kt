//! verdict: kotlinc 2.4.20 reject h=c52b200bce4f78f0 SYNTAX@3:31 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    try {} catch (e: Exception {}
//~^ K01001 catch-header
}

fun after() { val x: Int = "" }
//~^ K08001
