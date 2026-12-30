//! tests: K10004 pcla-unit-bound-callback-result
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=8d7eea58dc5e7ceb FINAL_UPPER_BOUND@5:10 UNUSED_EXPRESSION@10:9
interface Slot<T> { fun get(): T }
fun <T : Unit> build(action: (Slot<T>) -> T): T = TODO()
fun needsUnit(value: Unit) {}
fun coerces(value: String) {
    val result = build { slot ->
        needsUnit(slot.get())
        value
    }
    val known: Unit = result
}
