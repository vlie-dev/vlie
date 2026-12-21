//! expect: none
class Counter {
    var value: Int = 0
    fun plusAssign(n: Int): Int {
        value += n
        return value
    }
}
