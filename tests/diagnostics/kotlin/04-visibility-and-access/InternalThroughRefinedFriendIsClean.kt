//! expect: none
// ===== file: Lib.kt =====
// MODULE: commonMain
class A {
    internal val shared: Int = 0
}
// ===== file: CommonTest.kt =====
// MODULE: commonTest -> friend:commonMain
fun common(a: A) = a.shared
// ===== file: Test.kt =====
// MODULE: jvmTest -> refines:commonTest
fun platform(a: A) = a.shared
