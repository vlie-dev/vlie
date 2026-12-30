//! tests: K19005 loop-label
//! tests: K19004 loop-label
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=7a2ccb2743a3d900
fun ok(c: Boolean) {
    outer@ while (true) {
        inner@ while (true) {
            if (c) break@outer
            continue@inner
        }
    }
}
