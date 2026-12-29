//! verdict: kotlinc 2.4.20 accept h=981b8059abdc2e9a
//! tests: K04003 write-inside-owner
//! expect: none
class Counter {
    var count: Int = 0
        private set

    fun bump() { count++ }
}

fun read(counter: Counter): Int = counter.count
