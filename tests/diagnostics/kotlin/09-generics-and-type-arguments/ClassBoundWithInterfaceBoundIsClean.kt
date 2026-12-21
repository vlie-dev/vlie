//! expect: none
interface I
open class A

fun <T> f() where T : A, T : I = Unit
