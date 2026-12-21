//! expect: none
fun forEachInt(block: (Int) -> Unit) {}

fun use() {
    forEachInt { it }
}
