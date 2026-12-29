//! verdict: kotlinc 2.4.20 reject h=544af423551fbfbb UNRESOLVED_REFERENCE@7:18 UNRESOLVED_REFERENCE@12:18
interface Origin { val id: Int }
interface Detail { val label: String?; val number: Int }

fun branch(value: Origin): Int {
    if ((value as? Detail)?.label != null) return value.number
    return value.number //~ K06004 safe-cast-null-guard-escaped
}

fun afterGuard(value: Origin, stop: Boolean): Int {
    if ((value as? Detail)?.label == null && stop) return 0
    return value.number //~ K06004 safe-cast-null-guard-escaped
}
