//! verdict: kotlinc 2.4.20 reject h=c7b22f9acb1b18de SMARTCAST_IMPOSSIBLE@33:52
// Interpolating a captured, reassigned nullable local variable needs no smart
// cast, while an operation requiring a non-null receiver still reports K17005.
fun interpolatedAfterNullCheck(): (String?) -> String {
    var value: String? = null
    return { next ->
        val result = if (value != null) "value: $value" else "none"
        value = next
        result
    }
}

fun bracedInterpolationAfterNullCheck(): (String?) -> String {
    var value: String? = null
    return { next ->
        val result = if (value != null) "value: ${value}" else "none"
        value = next
        result
    }
}

fun interpolatedOutsideLambdaAfterNullCheck(): String {
    var value: String? = "ok"
    val reset = { value = null }
    val result = if (value != null) "value: $value" else "none"
    reset()
    return result
}

fun memberAccessInsideInterpolationNeedsSmartCast(): (String?) -> String {
    var value: String? = null
    return { next ->
        val result = if (value != null) "length: ${value.length}" else "none"
                                                // ^^^^^ K17005 lambda-write
        value = next
        result
    }
}
