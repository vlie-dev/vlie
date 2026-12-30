//! tests: K24005 local-shadow
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=585e1c60ebeed86a
open class Base(val n: Int)

class Widget : Base(run {
    val temp = 5
    temp * 2
}) {
    val temp: Int = 1
}
