//! verdict: kotlinc 2.4.20 reject h=21f3a49961e18983 SYNTAX@3:16 INITIALIZER_TYPE_MISMATCH@7:26
fun f(a: IntArray) {
    val b = a[0
//~^ K01002 index
}

fun after() { val x: Int = "" }
//~^ K08001
