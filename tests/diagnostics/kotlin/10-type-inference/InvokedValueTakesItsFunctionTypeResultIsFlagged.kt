// The result of invoking a value is checked as the function type gives it.
fun parameter(m: () -> String) { val x: Int = m() }
                                           // ^^^ K08001 invoked-parameter-result
class Holder(val p: () -> String) { fun read() { val e: Int = p() } }
                                                           // ^^^ K08001 invoked-property-result
