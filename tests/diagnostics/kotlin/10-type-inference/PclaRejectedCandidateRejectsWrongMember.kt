//! verdict: kotlinc 2.5.0 reject h=ab323f0ff53bd2c1 UNRESOLVED_REFERENCE@13:12
interface ChoiceSink<T> {
    fun get(): T
    fun put(value: T)
}
fun <T> chooseBody(block: ChoiceSink<T>.() -> Unit): T = TODO()
fun ChoiceSink<Int>.choose(value: String, tag: Int) {}
fun <T> ChoiceSink<T>.choose(value: T, tag: String) = put(value)
fun selected() {
    val result = chooseBody {
        choose(1, "tag")
    }
    result.length //~ K06004
}
