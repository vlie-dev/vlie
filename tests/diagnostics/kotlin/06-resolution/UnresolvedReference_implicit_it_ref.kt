//! verdict: kotlinc 2.4.20 accept h=160fa5acbb2110ef UNUSED_EXPRESSION@7:18
//! tests: K06004 implicit-it-ref
//! expect: none
fun forEachInt(block: (Int) -> Unit) {}

fun use() {
    forEachInt { it }
}
