//! verdict: kotlinc 2.4.20 accept h=914b8352539252c9
//! tests: K04002 internal-from-friends-ancestor
//! expect: none
// ===== file: Native.kt =====
// MODULE: nativeMain
class Platform {
    internal val shared: Int = 0
}
// ===== file: Apple.kt =====
// MODULE: appleMain -> refines:nativeMain
fun local(p: Platform) = p.shared
// ===== file: AppleTest.kt =====
// MODULE: appleTest -> friend:appleMain
fun testPlatform(p: Platform) = p.shared
