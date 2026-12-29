//! expect: none
// Reduced from Spring Data MongoDB's typed criteria tests (#3521).
import kotlin.reflect.KProperty
import kotlin.reflect.KProperty1

interface Shape<T>
class PointShape : Shape<List<Double>>
class Condition(val key: String)

infix fun KProperty<Shape<*>>.atMost(distance: Double): Condition = Condition(name)
infix fun Condition.atMost(distance: Double): Condition = this

@JvmName("div")
operator fun <T, M, P> KProperty1<T, M?>.div(other: KProperty1<M, P?>): KProperty1<T, P> = TODO()

@JvmName("divIterable")
operator fun <T, M, P> KProperty1<T, Collection<M?>?>.div(other: KProperty1<M, P?>): KProperty1<T, P> = TODO()

class Author(val name: String)
class Book(val author: Author, val editors: List<Author>)
class Building(val location: PointShape)

// The reference is a property, never a `Condition`.
fun receiverOfUnrelatedClass() {
    val first = Building::location atMost 3.0
    val chained: Condition = Building::location atMost 3.0 atMost 4.0
}

// `Author` is no collection, and `List<Author>` is no owner of `name`.
fun genericReceivers() {
    val named: KProperty1<Book, String> = Book::author.div(Author::name)
    val operator: KProperty1<Book, String> = Book::author / Author::name
    val throughCollection: KProperty1<Book, String> = Book::editors.div(Author::name)
}
