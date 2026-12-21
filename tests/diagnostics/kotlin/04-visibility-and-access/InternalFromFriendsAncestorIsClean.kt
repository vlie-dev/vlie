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
