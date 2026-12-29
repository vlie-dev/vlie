//! tests: K24005 lambda-shadow
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b998315c7ec39279
open class Base(val n: Int)

class Point(values: List<Int>, scale: Int) : Base(values.map { x -> x * scale }.sum()) {
    val x: Int = 0
}
