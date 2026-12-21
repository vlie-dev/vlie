//! expect: none
class Counter {
    var value: Int = 0
    operator fun plus(n: Int): Counter {
        return this
    }
}
