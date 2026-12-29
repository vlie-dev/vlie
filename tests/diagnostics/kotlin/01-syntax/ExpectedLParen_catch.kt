//! verdict: kotlinc 2.4.20 reject h=d625647e9a10211a SYNTAX@3:17 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    try {} catch { }
//~^ K01007 catch
}

fun after() { val x: Int = "" }
//~^ K08001
