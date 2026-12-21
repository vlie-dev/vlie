//! expect: none
// The call takes the overload its argument selects, the second declared, so
// its result is a `B` and the initializer matches.
class A
class B

fun f(a: A): A = a
fun f(b: B): B = b

val chosen: B = f(B())
