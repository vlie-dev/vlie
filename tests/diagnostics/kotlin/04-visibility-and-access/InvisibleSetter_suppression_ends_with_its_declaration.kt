//! tests: K04003 suppression-in-declaration
//! verdict: kotlinc 2.4.20 reject h=d8a066cdcbcff442 INVISIBLE_SETTER@14:13
class Counter {
    var count: Int = 0
        private set
}

@Suppress("INVISIBLE_SETTER")
fun reset(counter: Counter) {
    counter.count = 0
}

fun bump(counter: Counter) {
    counter.count = 1
    //~^ K04003 suppression-ends-with-its-declaration
}
