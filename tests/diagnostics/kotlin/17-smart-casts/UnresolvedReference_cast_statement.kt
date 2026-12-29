//! expect: none
//! tests: K06004 cast-statement
// A cast `x as T` that completes proves `x` a `T` for the code after it.
class Holder(val bytes: ByteArray)
fun statement(other: Any): Boolean { other as Holder; return other.bytes.isEmpty() }
fun nullable(other: Any?): Int { other as String; return other.length }
fun initializer(other: Any): Int { val s = other as String; return other.length + s.length }
class Outer {
    class Nested {
        fun same(other: Any): Boolean { other as Holder; return other.bytes.isEmpty() }
    }
}
