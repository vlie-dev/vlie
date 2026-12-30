//! verdict: kotlinc 2.5.0 reject h=6212534851dc50d7 UNRESOLVED_REFERENCE@15:25
interface NullableSink<A, B> {
    fun putA(value: A)
    fun putB(value: B)
    fun items(): MutableList<A?>
    fun values(items: MutableList<B?>)
}
fun <A, B> two(block: NullableSink<A, B>.() -> Unit): Pair<A, B> = TODO()
fun nullableOpen(): Int {
    val result = two {
        values(items())
        putA(1)
        putB(2)
    }
    return result.first.length //~ K06004
}
