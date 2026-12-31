//! tests: K15001 captured-alias-receiver
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=19c7d697758ff4bc
@RequiresOptIn
annotation class Marker

@Marker
class Marked {
    fun read(): Int = 1
}

@OptIn(Marker::class)
typealias Accepted = Marked

@OptIn(Marker::class)
class Holder(val item: Accepted)

fun capture(holder: Holder): Int {
    val value = holder.item
    val copy = value
    class Reader {
        fun read(): Int = value.read() + copy.read()
    }
    return Reader().read()
}
