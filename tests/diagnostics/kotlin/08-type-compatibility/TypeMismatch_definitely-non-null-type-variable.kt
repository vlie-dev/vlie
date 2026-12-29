//! tests: K08001 definitely-non-null-type-variable
//! verdict: kotlinc 2.4.20 reject h=3b64ab55d9672614 INITIALIZER_TYPE_MISMATCH@30:23 INITIALIZER_TYPE_MISMATCH@31:31 CANNOT_INFER_PARAMETER_TYPE@34:5 ARGUMENT_TYPE_MISMATCH@34:14
// `T & Any` leaves null out of a `T` that can hold it, and is the type a
// null check gives such a `T`.
interface Named { fun name(): String }

fun <T> nonNull(t: T): T & Any = t!!
fun <T : Any> takesAny(t: T): T = t

fun <T> variable(t: T, d: T & Any) {
    val any: Any = d
    val same: T = d
    val nullable: T? = d
    val asserted: Any = t!!
    if (t != null) {
        val checked: Any = t
        takesAny(t)
    }
    val left = t ?: return
    takesAny(left)
    takesAny(d)
    val text: String = nonNull("a")
    val stripped: String = nonNull<String?>(null)
}
fun <T : Named?> bounded(t: T) {
    val asserted: Named = t!!
    t!!.name()
    if (t != null) t.name()

    val wrong: String = nonNull(1) //~ K08001
    val wrongAsserted: String = t!! //~ K08001
}
fun <T> rejected(t: T) {
    takesAny(t) //~ K10005
}
