//! verdict: kotlinc 2.4.20 reject h=b07b5a8868529375 SYNTAX@3:22 SYNTAX@3:22 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    try {} catch (e: ) {}
//~^ K01010 catch-parameter
}

fun after() { val x: Int = "" }
//~^ K08001
