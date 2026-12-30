//! verdict: kotlinc 2.4.20 reject h=8c817c85f99456c2 INVISIBLE_REFERENCE@10:19
//! tests: K04002 invisible-internal-across-compilations
// ===== file: Lib.kt =====
// MODULE: lib
class A {
    internal val shared: Int = 0
}
// ===== file: Consumer.kt =====
// MODULE: app -> lib
fun use(a: A) = a.shared
               // ^^^^^^ K04002
