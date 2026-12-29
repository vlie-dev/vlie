//! verdict: kotlinc 2.4.20 accept h=b23e0f075314832a
//! expect: none
// A member extension of the implicit receiver takes an extension receiver
// that names the enclosing function's own type parameter.
import kotlin.reflect.KProperty1

interface QueryBuilder<T : Any> {
    infix fun <R> KProperty1<T, R>.eq(value: R)
    infix fun <R : Comparable<R>> KProperty1<T, R>.gt(value: R)
    infix fun <R> KProperty1<T, R>.`in`(items: Iterable<R>)
}

fun <T : Any> QueryBuilder<T>.idEq(property: KProperty1<T, String?>, value: String?) {
    property.eq(value)
}

fun <T : Any> QueryBuilder<T>.idGt(property: KProperty1<T, Int>, value: Int) {
    property.gt(value)
}

fun <T : Any> restrict(builder: QueryBuilder<T>, property: KProperty1<T, Any>, keys: Set<Any>) =
    builder.apply { property `in` keys }
