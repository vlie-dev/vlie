//! tests: K24005 destructuring-shadow
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=778a0110c18e4c4e
open class Base(val n: Int)

class Pair2 {
    operator fun component1(): Int = 1
    operator fun component2(): Int = 2
}

class Holder(p: Pair2) : Base(run {
    val (temp, other) = p
    temp + other
}) {
    val temp: Int = 1
}
