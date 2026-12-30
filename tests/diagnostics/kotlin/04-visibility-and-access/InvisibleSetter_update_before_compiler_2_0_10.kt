//! language-version: 2.0
//! kotlin-compiler: 2.0.0
//! expect: none
//! verdict: kotlinc 2.0.0 accept h=bfca6f3aa4540645
// This compiler checks the setter of `=` alone, and not that of an update.
open class Counter {
    var count: Int = 0
        private set
    var name: String = ""
        private set
}

fun update(counter: Counter) {
    counter.count += 1
    counter.count++
    --counter.count
    counter.name += "!"
}
