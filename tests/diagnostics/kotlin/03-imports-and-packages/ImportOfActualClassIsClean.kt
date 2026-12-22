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
