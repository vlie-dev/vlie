annotation class A(val v: IntArray)
@A([1, 2)
//~^ K01002 annotation-array
fun f() {}

fun after() { val x: Int = "" }
//~^ K08001
