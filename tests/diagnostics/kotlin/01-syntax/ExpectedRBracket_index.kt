fun f(a: IntArray) {
    val b = a[0
//~^ K01002 index
}

fun after() { val x: Int = "" }
//~^ K08001
