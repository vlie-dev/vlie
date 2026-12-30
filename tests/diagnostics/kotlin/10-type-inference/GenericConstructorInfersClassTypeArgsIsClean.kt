//! expect: none
//! verdict: kotlinc 2.4.20 accept h=af584c7eae61c582
class Box<T>(val value: T)

fun <T> Box<T>.twice(): Pair<T, T> = Pair(value, value)

fun use(): Pair<Int, Int> {
    val n: Int = Box(1).value
    val p: Pair<Int, Int> = Box(n).twice()
    return p
}
