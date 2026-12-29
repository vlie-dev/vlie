//! tests: K27013 at-stable
//! language-version: 2.2
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=4cad9fbe832c9d22
inline fun once(block: () -> Unit) = block()

fun scan(values: IntArray) {
    for (value in values) {
        once {
            if (value == 0) continue
            if (value == 1) break
        }
    }
}
