//! expect: none
//! tests: K05003 distinct-overloads
//! verdict: kotlinc 2.4.20 accept h=f297ec82ea133127
class A
class B

fun ok(x: A) {}

fun ok(x: B) {}

fun ok(x: A, y: B) {}

@JvmName("okNullable")
fun ok(x: A?) {}

fun A.ext() {}

fun B.ext() {}
