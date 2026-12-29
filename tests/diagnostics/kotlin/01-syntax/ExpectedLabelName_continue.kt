//! verdict: kotlinc 2.4.20 reject h=d351bdf640340a9e SYNTAX@3:28 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    while (true) { continue@ }
//~^ K01019 continue
}

fun after() { val x: Int = "" }
//~^ K08001
