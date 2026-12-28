//! expect: none
// ===== file: Expect.kt =====
// MODULE: commonMain
package p

expect class A
expect val x: Int
// ===== file: Actual.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

actual class A
actual val x: Int = 1
