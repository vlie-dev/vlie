//! expect: none
open class Base(val n: Int)

class Point(values: List<Int>, scale: Int) : Base(values.map { x -> x * scale }.sum()) {
    val x: Int = 0
}
