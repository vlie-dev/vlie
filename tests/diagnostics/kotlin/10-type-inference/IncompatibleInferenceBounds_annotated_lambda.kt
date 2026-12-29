//! tests: K10004 annotated-lambda
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=c32f804ad508d750
@Target(AnnotationTarget.EXPRESSION)
@Retention(AnnotationRetention.SOURCE)
annotation class Mark

inline fun <T> List<T>.each(action: (T) -> Unit) {
    for (element in this) action(element)
}

fun <T, R> List<T>.convert(transform: (T) -> R): List<R> = map(transform)

fun find(list: List<Int>): Int {
    list.each @Mark { if (it > 1) return it }
    list.each(@Mark { if (it > 2) return it })
    val own: List<String> = list.convert @Mark { it.toString() }
    val library: List<String> = list.map @Mark { it.toString() }
    return own.size + library.size
}
