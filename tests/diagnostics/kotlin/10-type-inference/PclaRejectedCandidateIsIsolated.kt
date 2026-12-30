//! verdict: kotlinc 2.5.0 accept h=46f53792721bd18f RETURN_VALUE_NOT_USED_COERCION@15:15
//! expect: none
interface ChoiceSink<T> {
    fun get(): T
    fun put(value: T)
}

fun <T> chooseBody(block: ChoiceSink<T>.() -> Unit): T = TODO()
fun ChoiceSink<Int>.choose(value: String, tag: Int) {}
fun <T> ChoiceSink<T>.choose(value: T, tag: String) = put(value)

fun selected(): Int {
    val result = chooseBody {
        choose("text", "tag")
        get().length
    }
    return result.length
}
