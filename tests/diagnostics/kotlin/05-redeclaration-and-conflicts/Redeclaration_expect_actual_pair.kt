//! verdict: kotlinc 2.4.20 accept h=e19cedac5585e548 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@9:1 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@15:1
//! expect: none
//! tests: K05001 expect-actual-pair
//! tests: K05002 expect-actual-pair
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
