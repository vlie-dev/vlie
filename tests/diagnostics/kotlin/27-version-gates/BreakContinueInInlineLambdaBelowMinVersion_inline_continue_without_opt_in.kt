//! tests: K27013 report-once
//! tests: K27013 inline-continue-without-opt-in
//! tests: K27013 below-stable
//! language-version: 2.1
//! verdict: kotlinc 2.4.21 reject h=8aaf4dcb55ca97b9 UNSUPPORTED_FEATURE@11:29 UNSUPPORTED_FEATURE@12:29
inline fun once(block: () -> Unit) = block()

fun scan(values: IntArray) {
    for (value in values) {
        once {
            if (value == 0) continue //~ K27013 inline-continue-without-opt-in
            if (value == 1) break //~ K27013 inline-break-without-opt-in
        }
    }
}
