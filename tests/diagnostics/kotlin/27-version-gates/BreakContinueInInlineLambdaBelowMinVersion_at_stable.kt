//! tests: K27013 at-stable
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=a3fa1cd42366a370
inline fun once(block: () -> Unit) = block()

fun scan(values: IntArray) {
    for (value in values) {
        once {
            if (value == 0) continue
            if (value == 1) break
        }
    }
}
