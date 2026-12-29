//! verdict: kotlinc 2.4.20 reject h=1f1f308e02eaa621 INITIALIZER_TYPE_MISMATCH@4:45 INITIALIZER_TYPE_MISMATCH@6:61
//! tests: K10003 invoked-value-takes-its-function-type-result
// The result of invoking a value is checked as the function type gives it.
fun parameter(m: () -> String) { val x: Int = m() }
                                           // ^^^ K08001 invoked-parameter-result
class Holder(val p: () -> String) { fun read() { val e: Int = p() } }
                                                           // ^^^ K08001 invoked-property-result
