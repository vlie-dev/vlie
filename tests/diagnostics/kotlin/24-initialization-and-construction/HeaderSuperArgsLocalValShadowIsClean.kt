//! expect: none
open class Base(val n: Int)

class Widget : Base(run {
    val temp = 5
    temp * 2
}) {
    val temp: Int = 1
}
