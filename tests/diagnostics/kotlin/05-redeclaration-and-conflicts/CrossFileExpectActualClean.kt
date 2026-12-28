//! expect: none
//! tests: K05001 expect-actual-pair
//! tests: K05002 expect-actual-pair
// No kotlinc accept verdict: placing expect and actual in one compilation scope
// exercises is_expect_actual_pair directly; kotlinc -Xmulti-platform reports
// EXPECT_AND_ACTUAL_IN_THE_SAME_MODULE (not REDECLARATION or CLASSIFIER_REDECLARATION).
// ===== file: Expect.kt =====
package p

expect class A
expect val x: Int
// ===== file: Actual.kt =====
package p

actual class A
actual val x: Int = 1
