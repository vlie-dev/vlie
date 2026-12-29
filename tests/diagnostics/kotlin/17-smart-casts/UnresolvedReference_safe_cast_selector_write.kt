//! verdict: kotlinc 2.4.20 reject h=c0a840b48d471727 UNRESOLVED_REFERENCE@8:20 UNRESOLVED_REFERENCE@12:87 UNRESOLVED_REFERENCE@18:20 UNRESOLVED_REFERENCE@23:20 UNRESOLVED_REFERENCE@29:25 UNRESOLVED_REFERENCE@34:84
interface Origin
interface Detail { val number: Int }

fun guard(value: Origin, other: Origin): Int {
    var current = value
    if ((current as? Detail)?.let { current = other; it.number } == null) return 0
    return current.number //~ K06004 safe-cast-selector-write
}
fun literal(value: Origin, other: Origin): Int {
    var current = value
    if ((current as? Detail)?.let { current = other; it.number } == 1) return current.number //~ K06004 safe-cast-selector-write
    return 0
}
fun assertion(value: Origin, other: Origin): Int {
    var current = value
    (current as? Detail)?.let { current = other; it.number }!!
    return current.number //~ K06004 safe-cast-selector-write
}
fun requirement(value: Origin, other: Origin): Int {
    var current = value
    requireNotNull((current as? Detail)?.let { current = other; it.number })
    return current.number //~ K06004 safe-cast-selector-write
}
fun match(value: Origin, other: Origin): Int {
    var current = value
    return when ((current as? Detail)?.let { current = other; it.number }) {
        null -> 0
        else -> current.number //~ K06004 safe-cast-selector-write
    }
}
fun selector(value: Origin, other: Origin): Int {
    var current = value
    return (current as? Detail)?.let { current = other; it.number }?.let { current.number } ?: 0 //~ K06004 safe-cast-selector-write
}
