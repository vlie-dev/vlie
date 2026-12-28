//! tests: K17005 nullable-use
//! expect: none
// A captured, reassigned nullable local variable under a null check reports
// nothing when the surrounding context already accepts its declared type.
fun acceptNull(s: String?) {}

fun nullableUses(): (String?) -> String? {
    var value: String? = null
    return { next ->
        val out = if (value != null) {
            val typed: String? = value
            var dst: String? = null
            dst = value
            val eq = value == "x"
            val chk = value is String
            val cast = value as? String
            val asserted = value!!
            val elvis = value ?: "fallback"
            val safeLen = value?.length
            val subject = when (value) {
                null -> 0
                else -> 1
            }
            acceptNull(value)
            println(typed)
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
