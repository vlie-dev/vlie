//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e21c8afb83301e74
//! tests: K06004 safe-cast-non-null-proofs
interface Origin { val id: Int }
interface Extra { val extra: Int }
interface Detail { val label: String?; val number: Int; val on: Boolean }

fun takeOrigin(value: Origin): Int = value.id

fun nestedGuard(value: Origin): Int {
    if (((value as? Extra) as? Detail)?.label == null) return 0
    return value.id + value.extra
}

fun nestedElvis(value: Origin): Int {
    (value as? Extra) as? Detail ?: return 0
    return value.extra
}

fun nestedSelector(value: Origin): Int = ((value as? Extra) as? Detail)?.let { value.extra } ?: 0

fun booleanLiteral(value: Origin): Int {
    if ((value as? Detail)?.on == true) return value.number
    return 0
}
fun stringLiteral(value: Origin): Int {
    if ("a" == (value as? Detail)?.label) return value.number
    return 0
}
fun nullableReceiver(value: Detail?): Int {
    if (value?.on == true) return value.number
    return 0
}
fun asserted(value: Origin): Int {
    (value as? Detail)?.label!!
    return value.number
}
fun required(value: Origin): Int {
    requireNotNull((value as? Detail)?.label)
    return value.number
}
fun checked(value: Origin): Int {
    checkNotNull((value as? Detail)?.label)
    return value.number
}
fun matched(value: Origin): Int = when ((value as? Detail)?.label) {
    null -> 0
    else -> value.number
}
fun originalType(value: Origin?): Int {
    if ((value as? Detail)?.label == null) return 0
    val origin: Origin = value
    return takeOrigin(value) + origin.id
}
fun typeTest(value: Origin?): Int {
    if (value is Detail) return takeOrigin(value)
    return 0
}
fun cast(value: Origin?): Int {
    value as Detail
    return takeOrigin(value)
}
