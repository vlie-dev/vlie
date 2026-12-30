//! verdict: kotlinc 2.4.20 accept h=ed23769c03e869b2
//! expect: none
//! tests: K10005 captured-receiver-nullable-projection
fun <T : Any> Array<out T?>.filterNonNullSource(): List<T> = emptyList()
fun <T : Any> Iterable<T?>.filterNonNullIter(): List<T> = emptyList()

fun takeStrings(vararg names: String): Int = names.size

fun varargNullable(vararg classes: String?): Int {
    val a: List<String> = classes.filterNonNullSource()
    val b: List<String> = classes.filterNotNull()
    return takeStrings(*a.toTypedArray()) + takeStrings(*b.toTypedArray())
}

fun starArrayAndList(arr: Array<*>, list: List<*>) {
    val a: List<Any> = arr.filterNonNullSource()
    val b: List<Any> = arr.filterNotNull()
    val c: List<Any> = list.filterNonNullIter()
    val d: List<Any> = list.filterNotNull()
}

fun <U> genericVararg(vararg xs: U?): List<U & Any> = xs.filterNonNullSource()
