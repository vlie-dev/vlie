//! verdict: kotlinc 2.4.20 accept h=17d8a85cf3a7c458
//! tests: K11003 integer-literal-takes-integral-parameter-type
//! expect: none
// An integer literal takes the integral type of the parameter it fits:
// `Byte`, `Short` and `Long` as well as `Int`, `vararg` elements included.
fun takeByte(b: Byte) {}
fun takeShort(s: Short) {}
fun takeLong(l: Long) {}
fun takeBytes(vararg b: Byte) {}
fun literals() { takeByte(1); takeShort(-2); takeLong(3); takeBytes(1, 2, 127) }
fun arrays(): ByteArray = byteArrayOf(1, 2)
class Outer {
    class Nested {
        fun bytes(): ByteArray = byteArrayOf(1, 2)
        fun shorts(): ShortArray = shortArrayOf(1, 2, 3)
    }
}
