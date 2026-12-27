//! verdict: kotlinc 2.4.20 reject h=81ea1762fd1b5310 UNSAFE_CALL@9:10 UNSAFE_CALL@14:13 UNSAFE_CALL@19:10 UNSAFE_CALL@23:14 UNSAFE_CALL@28:19 SMARTCAST_IMPOSSIBLE@34:12 SMARTCAST_IMPOSSIBLE@39:9
// A null value of `x?.f()`, an Elvis whose fallback completes, and a test
// that null passes prove nothing about `x`, and a property that can change
// keeps no smart cast.
class Box(var name: String?)

fun isNull(x: String?): Int =
    if (x?.lowercase() == null) {
        x.length //~ K12004 null-result
    } else 0

fun completes(x: String?): Int {
    x?.lowercase() ?: ""
    return x.length //~ K12004 elvis-completes
}

fun nullableTest(x: String?): Int =
    if (x?.lowercase() is String?) {
        x.length //~ K12004 nullable-type-test
    } else 0

fun nullEntry(x: String?): Int = when (x?.lowercase()) {
    null -> x.length //~ K12004 null-entry
    else -> 0
}

fun either(x: String?): Int = when (x?.lowercase()) {
    "a", null -> x.length //~ K12004 null-or-value-entry
    else -> 0
}

fun mutable(b: Box?): Int {
    b?.name ?: return 0
    return b.name.length //~ K17001 qualified-leaf
}

fun mutableLink(b: Box?): Int? =
    b?.name?.compareTo(
        b.name.lowercase() //~ K17001 qualified-leaf
    )
