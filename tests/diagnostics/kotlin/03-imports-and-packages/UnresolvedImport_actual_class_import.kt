//! verdict: kotlinc 2.4.20 accept h=7b1f1853bbfbbcf0 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@7:1 EXPECT_ACTUAL_CLASSIFIERS_ARE_IN_BETA_WARNING@17:1
//! tests: K03001 actual-class-import
//! expect: none
// ===== file: Expect.kt =====
// MODULE: commonMain
package p
expect class Clock() {
    fun hours(): Int
}
// ===== file: Common.kt =====
// MODULE: commonMain
package p
class Holder(val clock: Clock)
// ===== file: Actual.kt =====
// MODULE: jvmMain -> refines:commonMain
package p
actual class Clock actual constructor() {
    actual fun hours(): Int = 1
    fun nanos(): Long = 1L
}
// ===== file: Use.kt =====
// MODULE: jvmMain -> refines:commonMain
package q
import p.Clock
import p.Holder
fun own(h: Holder): Clock = h.clock
fun nanos(h: Holder): Long = h.clock.nanos()
