//! expect: none
class Annotated(@Suppress("unused") data: Int, private vararg open: String) {
    val count: Int = data + open.size
}
class value
fun consume(block: (value) -> Unit) = block(value())
fun loop(items: List<Int>): Int {
    var sum = 0
    for (@Suppress("unused") data in items) {
        sum += data
    }
    return sum
}
