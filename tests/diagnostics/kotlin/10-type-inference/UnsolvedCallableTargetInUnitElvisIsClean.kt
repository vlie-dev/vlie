//! tests: K06008 unsolved-callable-target-with-unit-elvis
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=eea66396971d2783
fun resolve(value: String): String = value
fun resolve(value: Int) {}

fun <R, T> obtain(factory: () -> (T) -> R): R? = null
fun consume(block: () -> Unit) {}
fun done() {}

fun test() {
    consume {
        obtain { ::resolve } ?: done()
    }
}
