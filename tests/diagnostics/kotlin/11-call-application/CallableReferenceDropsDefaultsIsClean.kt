//! verdict: kotlinc 2.4.20 accept h=f29c06c118dd63a8
//! expect: none
// A reference to a function whose further parameters have defaults adapts to
// a function type without them.
object Codec {
    fun decode(source: String, start: Int = 0): Int = source.length + start
}

object Overloaded {
    fun decode(source: String, start: Int = 0): Int = source.length + start

    fun decode(source: ByteArray, start: Int = 0): Int = source.size + start
}

fun single(value: String?): Int? = value?.let(Codec::decode)

fun overloaded(value: String?): Int? = value?.let(Overloaded::decode)
