//! tests: K12004 elvis-and-nullable-typealias
//! verdict: kotlinc 2.5.0 reject h=fefa00e282f1b779 UNSAFE_CALL@20:32 UNSAFE_CALL@35:25 UNSAFE_CALL@38:23
interface Box {
    val value: Int
}

typealias MaybeBox = Box?

inline fun <reified T : Box> boundedReifiedCheck(x: Any?, t: T): Int {
    val a = t.value
    val b = if (x is T) x.value else 0
    return a + b
}

fun <T> definitelyNonNullParam(x: T & Any): Int {
    return x.hashCode()
}

fun nullableTypeAliasCheck(x: Any?): Int {
    return if (x is MaybeBox) x.value else 0
                           // ^ K12004
}

fun elvisNarrowing(x: String?, y: String?, flag: Boolean): Int {
    val fallbackNull = x ?: null
    val nested = x ?: (y ?: "ok")
    var mut: String? = null
    val sideEffect = mut ?: if (flag) {
        mut = "a"
        null
    } else {
        mut = "b"
        null
    }
    val a = fallbackNull.length
         // ^^^^^^^^^^^^ K12004
    val b = nested.length
    val c = sideEffect.length
         // ^^^^^^^^^^ K12004
    return a + b + c
}
