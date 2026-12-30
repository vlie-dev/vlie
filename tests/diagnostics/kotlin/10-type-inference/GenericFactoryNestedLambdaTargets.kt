//! verdict: kotlinc 2.4.20 accept h=be3c686fd512492a
//! tests: K10003 generic-factory-nested-lambda-targets
//! tests: K10006 generic-factory-nested-lambda-targets
//! expect: none
class Codec<A, B>(val kind: Class<B>, val read: (A) -> B, val write: (B) -> A) {
    companion object {
        inline operator fun <A, reified B> invoke(
            noinline read: (A) -> B,
            noinline write: (B) -> A
        ) = Codec(B::class.java, read, write)
    }
}
class Stamp(val number: Long)
interface Config<T> {
    fun <R> add(codec: Codec<Double, R>): Config<T>
}
inline fun <T, reified R> Config<T>.add(
    noinline read: (Double) -> R,
    noinline write: (R) -> Double
) = add(Codec(read, write))
fun <T> Config<T>.configure() = apply {
    add(Codec({ Stamp(it.toLong()) }, { it.number.toDouble() }))
}
fun <T> configureDirect(config: Config<T>): Config<T> =
    config.add(Codec({ Stamp(it.toLong()) }, { it.number.toDouble() }))
