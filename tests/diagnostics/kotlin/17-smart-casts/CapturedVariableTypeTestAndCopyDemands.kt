//! verdict: kotlinc 2.4.20 reject h=0b4367afe22046b0 SMARTCAST_IMPOSSIBLE@15:34 SMARTCAST_IMPOSSIBLE@26:35 SMARTCAST_IMPOSSIBLE@37:21 UNSAFE_CALL@50:24 UNSAFE_CALL@67:25 UNSAFE_CALL@69:31 UNSAFE_CALL@71:29 SMARTCAST_IMPOSSIBLE@80:30 UNSAFE_CALL@86:20
// Captured mutable locals and mutable member properties keep K17005/K17001
// when the consumer demands the narrowed type, and accepted unstable reads
// propagate their declared nullable type to downstream assignments and untyped
// copies (including if/when branches), reporting K12004 on member calls.
class Box(var name: String?, var anyVal: Any?)

fun acceptNullableString(s: String?) {}
fun <T : Any> requireNonNullGeneric(v: T) {}

fun narrowTypeTestDemands(): (Any?) -> Unit {
    var value: Any? = null
    return { next ->
        if (value is String) {
            acceptNullableString(value)
                              // ^^^^^ K17005 lambda-write
        }
        value = next
    }
}

fun boundedGenericNonNullDemand(): (String?) -> Unit {
    var value: String? = null
    return { next ->
        if (value != null) {
            requireNonNullGeneric(value)
                               // ^^^^^ K17005 lambda-write
        }
        value = next
    }
}

fun functionValueNonNullDemand(consume: (String) -> Unit): (String?) -> Unit {
    var value: String? = null
    return { next ->
        if (value != null) {
            consume(value)
                 // ^^^^^ K17005 lambda-write
        }
        value = next
    }
}

fun downstreamAssignmentKeepsDeclaredType(): (String?) -> Unit {
    var value: String? = null
    return { next ->
        if (value != null) {
            var dst: String? = null
            dst = value
            println(dst.length)
                 // ^^^ K12004 nullable-receiver
        }
        value = next
    }
}

fun downstreamUntypedCopyKeepsDeclaredType(cond: Boolean, k: Int): (String?) -> Unit {
    var value: String? = null
    return { next ->
        if (value != null) {
            val copy = value
            val branchCopy = if (cond) value else "z"
            val whenCopy = when (k) {
                1 -> value
                else -> "z"
            }
            println(copy.length)
                 // ^^^^ K12004 nullable-receiver
            println(branchCopy.length)
                 // ^^^^^^^^^^ K12004 nullable-receiver
            println(whenCopy.length)
                 // ^^^^^^^^ K12004 nullable-receiver
        }
        value = next
    }
}

fun memberPropertyTypeTestAndAssignment(b: Box) {
    if (b.anyVal is String) {
        acceptNullableString(b.anyVal)
                          // ^^^^^^^^ K17001 non-null-parameter
    }
    if (b.name != null) {
        var dst: String? = null
        dst = b.name
        println(dst.length)
             // ^^^ K12004 nullable-receiver
    }
}
