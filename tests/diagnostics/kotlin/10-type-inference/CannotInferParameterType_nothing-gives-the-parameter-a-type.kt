//! verdict: kotlinc 2.4.20 reject h=f53a231cfa68e65f VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@26:21
// `let` and `also` on a receiver of a type parameter's type give the lambda's
// parameter that type, here also after a safe `invoke` of a function-typed
// property. A lambda that nothing gives a type still reports.
class Prop<T>(val mapper: ((String?, Int) -> T?)? = null)

fun <T> safeInvoke(p: Prop<T>, s: String?): T? {
    p.mapper
        ?.invoke(s, 1)
        ?.let { newValue ->
            return newValue
        }
    return null
}

fun <T> plain(x: T) {
    x.let { value -> value }
}

fun <T> nullable(x: T?) {
    x?.also { value -> value }
}

fun <T> nearMiss(p: Prop<T>, s: String?) {
    p.mapper?.invoke(s, 1)
    val untyped = { other -> other } //~ K10006 nothing-gives-the-parameter-a-type
}
