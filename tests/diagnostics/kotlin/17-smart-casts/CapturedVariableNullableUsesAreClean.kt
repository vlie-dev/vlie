//! tests: K17005 nullable-use
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0ff52823d48aa7a5
// A captured, reassigned nullable local variable under a null check or type
// test reports nothing when the surrounding context already accepts its
// declared type.
fun acceptNull(s: String?) {}
fun acceptAny(a: Any?) {}
fun <T> takeGeneric(v: T) {}

fun nullableUses(consume: (String?) -> Unit): (String?) -> String? {
    var value: String? = null
    return { next ->
        val out = if (value != null) {
            val typed: String? = value
            val copy = value
            var dst: String? = null
            dst = value
            val eq = value == "x"
            val chk = value is String
            val cast = value as? CharSequence
            val asserted = value!!
            val elvis = value ?: "fallback"
            val safeLen = value?.length
            val subject = when (value) {
                "a" -> 0
                else -> 1
            }
            acceptNull(value)
            acceptNull(copy)
            consume(value)
            takeGeneric<String?>(value)
            println(typed)
            println(copy)
            println(dst)
            println(eq)
            println(chk)
            println(cast)
            println(asserted)
            println(elvis)
            println(safeLen)
            println(subject)
            value
        } else {
            null
        }
        value = next
        out
    }
}

fun broadTypeTestUses(): (Any?) -> Any? {
    var value: Any? = null
    return { next ->
        val out: Any? = if (value is String) {
            val wide: Any? = value
            val interpolated = "value: $value"
            acceptAny(value)
            println(wide)
            println(interpolated)
            value
        } else {
            null
        }
        value = next
        out
    }
}
