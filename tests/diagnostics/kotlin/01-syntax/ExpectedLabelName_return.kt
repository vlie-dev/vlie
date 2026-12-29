//! verdict: kotlinc 2.4.20 reject h=5f154dc4391a91a6 SYNTAX@3:11 INITIALIZER_TYPE_MISMATCH@7:26
fun f() {
    return@
//~^ K01019 return
}

fun after() { val x: Int = "" }
//~^ K08001
