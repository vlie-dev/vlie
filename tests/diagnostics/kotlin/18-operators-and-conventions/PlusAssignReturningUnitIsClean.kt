//! expect: none
class Counter {
    var value: Int = 0
    operator fun plusAssign(n: Int): Unit {
        value += n
    }
}
