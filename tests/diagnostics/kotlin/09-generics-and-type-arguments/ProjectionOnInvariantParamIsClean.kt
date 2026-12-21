//! expect: none
class Box<T>(val value: T)

fun f(): Box<out String>? = null
