//! verdict: kotlinc 2.4.20 reject h=07ec259ada30dccd SMARTCAST_IMPOSSIBLE@11:34 SMARTCAST_IMPOSSIBLE@22:21 UNSAFE_CALL@35:24 UNSAFE_CALL@47:25
// Captured mutable locals keep K17005 when the consumer demands the narrowed
// type, and accepted unstable reads propagate their declared nullable type to
// downstream assignments and untyped copies (reporting K12004 on member calls).
fun acceptNullableString(s: String?) {}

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

fun downstreamUntypedCopyKeepsDeclaredType(): (String?) -> Unit {
    var value: String? = null
    return { next ->
        if (value != null) {
            val copy = value
            println(copy.length)
                 // ^^^^ K12004 nullable-receiver
        }
        value = next
    }
}
