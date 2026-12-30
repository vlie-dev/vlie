//! verdict: kotlinc 2.5.0 accept h=d31cc5771e73b9bb
//! expect: none
interface NullableSink<A, B> {
    fun putA(value: A)
    fun putB(value: B)
    fun items(): MutableList<A?>
    fun values(items: MutableList<B?>)
}
fun <A, B> two(block: NullableSink<A, B>.() -> Unit): Pair<A, B> = TODO()
fun nullableOpen(): Pair<String, String> {
    val result = two {
        values(items())
        putA("text")
        putB("more")
    }
    return result
}
