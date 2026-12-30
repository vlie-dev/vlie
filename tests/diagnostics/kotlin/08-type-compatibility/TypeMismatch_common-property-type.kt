//! tests: K08001 common-property-type
//! no-stdlib-modules: commonMain
//! verdict: kotlinc 2.4.20 reject h=24549dace13c1e17 INITIALIZER_TYPE_MISMATCH@22:22
// ===== file: p/Common.kt =====
// MODULE: commonMain
package p

class Counter {
    var current: Int = 0
    inner class Mark {
        val start: Int = current
    }
}
// ===== file: p/Jvm.kt =====
// MODULE: jvmMain -> refines:commonMain
package p

fun use(counter: Counter) {
    val ok: Int = counter.current
    val mark: Counter.Mark = counter.Mark()
    val start: Int = mark.start
    val bad: Boolean = counter.current //~ K08001
}
