//! tests: K17005 nullable-use
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=6b559fbdc29211ef
// A captured, reassigned nullable local variable or mutable member property
// under a null check or type test reports nothing when the surrounding context
// already accepts its declared type.
import java.util.Objects
import java.util.Optional

class Box(var name: String?)

fun acceptNull(s: String?) {}
fun acceptAny(a: Any?) {}
fun <T> id(v: T): T = v
fun <T> takeGeneric(v: T) {}

fun nullableUses(consume: (String?) -> Unit, cond: Boolean, k: Int): (String?) -> String? {
    var value: String? = null
    return { next ->
        val out = if (value != null) {
            val typed: String? = value
            val copy = value
            val branchCopy = if (cond) value else "z"
            val whenCopy = when (k) {
                1 -> value
                else -> "z"
            }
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
            acceptNull(branchCopy)
            acceptNull(whenCopy)
            consume(value)
            takeGeneric<String?>(value)
            val echoed = id(value)
            val opt = Optional.ofNullable(value)
            val req = Objects.requireNonNull(value)
            println(typed)
            println(copy)
            println(branchCopy)
            println(whenCopy)
            println(dst)
            println(eq)
            println(chk)
            println(cast)
            println(asserted)
            println(elvis)
            println(safeLen)
            println(subject)
            println(echoed)
            println(opt)
            println(req)
            value
        } else {
            null
        }
        value = next
        out
    }
}

fun memberPropertyGenericUses(b: Box, cond: Boolean) {
    if (b.name != null) {
        val echoed = id(b.name)
        val opt = Optional.ofNullable(b.name)
        val req = Objects.requireNonNull(b.name)
        val branchCopy = if (cond) b.name else "z"
        acceptNull(branchCopy)
        println(echoed)
        println(opt)
        println(req)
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
