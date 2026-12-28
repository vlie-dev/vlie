//! expect: none
//! tests: K05001 distinct-receivers-and-contexts
//! tests: K05001 type-parameter-receiver
//! verdict: kotlinc 2.4.20 accept h=2b80f61a6387c215
// Properties and functions of one name are apart when their extension
// receivers or their context parameters are.
class A
class B

val CharArray.last: Int get() = size - 1
val ByteArray.last: Int get() = size - 1
val Int.unit: Long get() = 1L
val Long.unit: Long get() = 1L
val <T> T.any: Int get() = 1
val <T> List<T>.any: Int get() = 1

context(a: A) val held: Int get() = 1
context(b: B) val held: Int get() = 2
context(a: A) fun hold() {}
context(b: B) fun hold() {}
