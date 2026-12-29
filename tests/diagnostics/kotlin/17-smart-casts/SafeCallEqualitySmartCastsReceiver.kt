//! verdict: kotlinc 2.4.20 reject h=935b6b10aafb1838 UNSAFE_CALL@33:42 UNSAFE_CALL@38:44 SMARTCAST_IMPOSSIBLE@44:44 UNSAFE_CALL@49:45 UNSAFE_CALL@52:44 UNSAFE_CALL@58:65 UNSAFE_CALL@64:66 UNSAFE_CALL@70:27 ARGUMENT_TYPE_MISMATCH@78:80 ARGUMENT_TYPE_MISMATCH@79:89 ARGUMENT_TYPE_MISMATCH@85:62 ARGUMENT_TYPE_MISMATCH@90:23 ARGUMENT_TYPE_MISMATCH@96:84
// A true equality with a non-null value proves the safe-call receiver is non-null.
class Address(val scheme: String, val host: String)
object Schemes { val FILE: String = "file" }
const val FILE_SCHEME = "file"

fun literal(base: Address?): String {
    if (base?.scheme == "file") return base.host
    return ""
}

fun property(base: Address?): String {
    if (base?.scheme == Schemes.FILE) return base.host
    return ""
}

fun parameter(base: Address?, scheme: String): String {
    if (base?.scheme == scheme) return base.host
    return ""
}

fun constant(base: Address?): String {
    if (base?.scheme == FILE_SCHEME) return base.host
    return ""
}

fun reversed(base: Address?, scheme: String): String {
    if (scheme == base?.scheme) return base.host
    return ""
}

fun nullComparison(base: Address?): String {
    if (base?.scheme == null) return base.host //~ K12004 null-result
    return ""
}

fun nullableComparison(base: Address?, scheme: String?): String {
    if (base?.scheme == scheme) return base.host //~ K12004 nullable-comparison
    return ""
}

class Holder(var base: Address?) {
    fun unstable(scheme: String): String {
        if (base?.scheme == scheme) return base.host //~ K17001 mutable-receiver
        return ""
    }
}

fun unguarded(base: Address?): String = base.host //~ K12004 unguarded-receiver

fun unequal(base: Address?, scheme: String): String {
    if (base?.scheme != scheme) return base.host //~ K12004 unequal-result
    return ""
}

fun reassigned(input: Address?, scheme: String): String {
    var base = input
    if (base?.scheme == run { base = null; scheme }) return base.host //~ K12004 write-in-comparison
    return ""
}

class Comparator(var scheme: String?) {
    fun unstableOperand(base: Address?): String {
        if (scheme != null && base?.scheme == scheme) return base.host //~ K12004 unstable-comparison-value
        return ""
    }

    fun unstableEntry(base: Address?): String {
        if (scheme != null) return when (base?.scheme) {
            scheme -> base.host //~ K12004 unstable-entry-value
            else -> ""
        }
        return ""
    }
}

fun takesAny(a: Any) = a
fun <T : CharSequence?> template(t: T, n: Int): Any = if (t == "x$n") takesAny(t) else "" //~ K11003 template
fun <T : CharSequence?> templateEntry(t: T, n: Int): Any = when (t) { "x$n" -> takesAny(t); else -> "" } //~ K11003 template-entry

class Tag
class Slot { var tag = System.getProperties()!!.get("k") }
fun use(t: Tag) = t
fun unstableSafeCall(x: Slot?, z: Tag?): Any {
    if (x != null && x.tag is Tag && x?.tag == z) return use(z) //~ K11003 nullable-comparison
    return ""
}
fun unstableSafeCallEntry(x: Slot?, z: Tag?): Any {
    if (x != null && x.tag is Tag) return when (z) {
        x?.tag -> use(z) //~ K11003 nullable-entry
        else -> ""
    }
    return ""
}

fun <T : CharSequence?> interpolatedLiteral(t: T): Any = if (t == "${1}") takesAny(t) else "" //~ K11003 interpolated-literal
