//! tests: K10003 pcla-uninformed-generic-base
//! verdict: kotlinc 2.5.0 reject h=a38a24a92e025f85 CANNOT_INFER_PARAMETER_TYPE@10:12 CANNOT_INFER_PARAMETER_TYPE@11:16
interface Base<T>
interface Slot<T> : Base<T> { fun put(value: T) }
interface FixedBaseSlot<T> : Base<String> { fun put(value: T) }
fun <T> build(action: suspend Slot<T>.() -> Unit): T = TODO()
fun <T> buildFixed(action: suspend FixedBaseSlot<T>.() -> Unit): T = TODO()
fun Base<*>.starBase() {}
fun Base<String>.stringBase() {}
val star = build { starBase() } //~ K10003
val specific = buildFixed { stringBase() } //~ K10003
val informed = build { starBase(); put("text") }
val informedFixed = buildFixed { put(1); stringBase() }
