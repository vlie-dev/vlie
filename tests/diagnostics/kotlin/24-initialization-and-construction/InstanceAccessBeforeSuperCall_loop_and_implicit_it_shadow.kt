//! tests: K24005 loop-and-implicit-it-shadow
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=597e24d089f44719
open class Base(val x: Int)
class D : Base(run { var sum = 0; for (n in 1..2) { sum += n }; sum + 1.let { it } }) {
    val n = 1
    val it = 2
}
