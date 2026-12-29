//! verdict: kotlinc 2.4.20 accept h=5ab0a5c3d699735e
//! expect: none
// The calls in the builder lambda fix `T`, also when the builder call is
// itself the receiver of a call and no expected type reaches it.
import kotlin.reflect.KProperty1

interface Query<T : Any> {
    fun toList(): List<T>
}

interface QueryBuilder<T : Any> {
    infix fun <R> KProperty1<T, R>.eq(value: R)
    infix fun <R> KProperty1<T, R>.predicate(predicate: (R) -> Boolean)
}

fun <T : Any> QueryBuilder<T>.idEq(property: KProperty1<T, Int?>, value: Int?) {}

fun <T : Any> query(block: QueryBuilder<T>.() -> Unit): Query<T> = TODO()

class Data(val id: Int, val ids: List<Int>)

fun byInfixCall(id: Int): List<Data> = query {
    Data::id eq id
}.toList()

fun byLambdaParameter(id: Int, user: Int?): List<Data> = query {
    Data::ids predicate { ids -> id in ids }
    user?.let { idEq(Data::id, it) }
}.toList()
