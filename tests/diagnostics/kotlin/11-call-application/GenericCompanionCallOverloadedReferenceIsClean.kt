//! tests: K06008 generic-companion-call-overloaded-reference
//! tests: K11002 generic-companion-call-overloaded-reference
//! verdict: kotlinc 2.4.20 accept h=6fcdd6ef2a3286db
//! expect: none
class Codec<A, B>(val kind: Class<B>, val read: (A) -> B, val write: (B) -> A) {
    @JvmName("decode")
    operator fun invoke(input: A): B = read(input)

    @JvmName("encode")
    operator fun invoke(output: B): A = write(output)

    companion object {
        inline operator fun <A, reified B> invoke(
            noinline read: (A) -> B,
            noinline write: (B) -> A
        ): Codec<A, B> = Codec(B::class.java, read, write)
    }
}

fun <T> sequenceCodec(element: Codec<String, T>): Codec<String, List<T>> =
    Codec<String, List<T>>(
        read = { text -> text.split(';').map(element::invoke) },
        write = { items -> items.joinToString(transform = element::invoke) }
    )

fun <T> references(items: List<T>, element: Codec<String, T>): String {
    val encode: (T) -> CharSequence = element::invoke
    return items.joinToString(transform = element::invoke) + items.joinToString(transform = encode)
}
