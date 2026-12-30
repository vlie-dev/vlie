//! tests: K27013 early-opt-in
//! language-version: 2.1
//! options: -Xnon-local-break-continue
//! expect: none
//! verdict: kotlinc 2.4.21 accept h=4f5ebed62928c30b
inline fun once(block: () -> Unit) = block()

fun scan(values: IntArray) {
    for (value in values) {
        once {
            if (value == 0) continue
            if (value == 1) break
        }
    }
}
