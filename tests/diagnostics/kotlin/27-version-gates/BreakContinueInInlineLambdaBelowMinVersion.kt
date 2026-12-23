//! language-version: 2.1
//! verdict: kotlinc 2.4.20 reject h=fb5df2c149447883 UNSUPPORTED_FEATURE@8:29 UNSUPPORTED_FEATURE@9:29
inline fun once(block: () -> Unit) = block()

fun scan(values: IntArray) {
    for (value in values) {
        once {
            if (value == 0) continue //~ K27013 inline-continue-without-opt-in
            if (value == 1) break //~ K27013 inline-break-without-opt-in
        }
    }
}
