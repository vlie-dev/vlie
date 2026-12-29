//! verdict: kotlinc 2.4.20 reject h=a0a4f106484e73b4 SYNTAX@3:9 INITIALIZER_TYPE_MISMATCH@7:26
annotation class A(val v: IntArray)
@A([1, 2)
//~^ K01002 annotation-array
fun f() {}

fun after() { val x: Int = "" }
//~^ K08001
