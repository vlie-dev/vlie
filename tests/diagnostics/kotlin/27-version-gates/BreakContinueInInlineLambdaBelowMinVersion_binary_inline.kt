//! language-version: 2.1
//! tests: K27013 binary-inline
//! verdict: kotlinc 2.4.21 reject h=51d31bc3e67720fa UNSUPPORTED_FEATURE@6:31
fun scan(values: IntArray) {
    for (value in values) {
        run { if (value == 0) break } //~ K27013 binary-inline
    }
}
