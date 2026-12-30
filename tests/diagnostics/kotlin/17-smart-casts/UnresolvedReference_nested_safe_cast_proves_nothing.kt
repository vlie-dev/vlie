//! verdict: kotlinc 2.5.0 reject h=6b1b9dec57512c62 UNRESOLVED_REFERENCE@9:18 UNRESOLVED_REFERENCE@14:18 UNRESOLVED_REFERENCE@18:56 UNRESOLVED_REFERENCE@23:18 UNRESOLVED_REFERENCE@29:18
//! tests: K06004 nested-safe-cast-proves-nothing
interface Origin { val id: Int }
interface Extra { val extra: Int }
interface Detail { val label: String?; val number: Int; fun only(): Int }

fun guard(value: Origin): Int {
    if (((value as? Extra) as? Detail)?.label == null) return 0
    return value.number //~ K06004
}

fun elvis(value: Origin): Int {
    (value as? Extra) as? Detail ?: return 0
    return value.number //~ K06004
}

fun selector(value: Origin): Int {
    return ((value as? Extra) as? Detail)?.let { value.number } ?: 0 //~ K06004
}

fun method(value: Origin): Int {
    (value as? Extra) as? Detail ?: return 0
    return value.only() //~ K06004
}

fun shadowed(value: Origin): Int {
    fun requireNotNull(value: Any?) {}
    requireNotNull((value as? Detail)?.label)
    return value.number //~ K06004
}
