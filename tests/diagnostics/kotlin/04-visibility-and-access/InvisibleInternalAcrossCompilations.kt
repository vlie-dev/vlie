// ===== file: Lib.kt =====
// MODULE: lib
class A {
    internal val shared: Int = 0
}
// ===== file: Consumer.kt =====
// MODULE: app -> lib
fun use(a: A) = a.shared
               // ^^^^^^ K04002
