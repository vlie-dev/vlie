//! expect: none
//! tests: K05001 expect-actual-pair
//! tests: K05002 expect-actual-pair
// ===== file: Expect.kt =====
package p

expect class A
expect val x: Int
// ===== file: Actual.kt =====
package p

actual class A
actual val x: Int = 1
