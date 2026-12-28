//! verdict: kotlinc 2.4.20 accept h=1a3c9f0cafce5451
//! expect: none
class Annotated(@Suppress("unused") data: Int, vararg open: String) {
    val count: Int = data + open.size
}
class value
class data<T>
fun consume(block: (value) -> Unit) = block(value())
fun consumeNullable(block: (value?) -> Unit) = block(null)
fun consumeGeneric(block: (data<Int>) -> Unit) = block(data())
fun count(vararg data: Int): Int = data.size
var total: Int = 0
    set(data) {
        field = data
    }
fun destructure(pairs: List<Pair<Int, Int>>): List<Int> =
    pairs.map { (data, value) -> data + value }
fun plainLoop(items: List<Int>): Int {
    var sum = 0
    for (data in items) {
        sum += data
    }
    return sum
}
fun loop(items: List<Int>): Int {
    var sum = 0
    for (@Suppress("unused") data in items) {
        sum += data
    }
    return sum
}
