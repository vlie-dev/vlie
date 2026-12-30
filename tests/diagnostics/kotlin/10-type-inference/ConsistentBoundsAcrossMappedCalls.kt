//! tests: K10004 consistent-bounds-across-mapped-calls
//! verdict: kotlinc 2.4.20 accept h=bf0a1ebba9643eb2
//! expect: none
class Primitive(val value: Int)
class Spec<T> {
    fun <U> map(read: (T) -> U, write: (U) -> T): Spec<U> = Spec()
}
fun ints(): Spec<Int> = Spec()
fun mapped() = ints().map(::Primitive, Primitive::value)
fun chained() = Spec<String>().map({ it.toInt() }, { it.toString() })
    .map(::Primitive, Primitive::value)
class Field<T>(val name: String)
class Condition
infix fun <T> Field<T>.equal(value: T): Condition = Condition()
fun <T> Field<T>.between(low: T, high: T): Condition = Condition()
fun <T> filters(field: Field<T>, value: T): Condition = field equal value
fun conditions(field: Field<Int>): Condition = field.between(1, 2)
fun nullable(field: Field<String>, value: String?) = value?.let { field equal it }
class Loader<T>(val receive: () -> T)
fun <T> load(loader: Loader<T>): T = loader.receive()
fun loadValue() = load(Loader { Primitive(1) })

interface Operation
class Remove : Operation
class Insert : Operation
class Store
fun interface Modifier<T> : (T, Store) -> Unit
fun <T> Store.update(operation: T, modify: Modifier<T>) = modify(operation, this)
val remove = Modifier<Remove> { _, _ -> }
val insert = Modifier<Insert> { _, _ -> }
fun Store.applyAll(operations: List<Operation>) {
    operations.forEach {
        when (it) {
            is Remove -> update(it, remove)
            is Insert -> update(it, insert)
            else -> error("unsupported")
        }
    }
}
typealias Handler<C> = (String, C) -> String
typealias HandlerLoader<C> = (Map<String, String>) -> Handler<C>
fun <I, O> HandlerLoader(convert: (I, Int) -> O): HandlerLoader<Int> =
    { { input, _ -> input } }
infix fun <C> String.bind(loader: HandlerLoader<C>): HandlerLoader<C> = loader
fun loader() = "event" bind HandlerLoader { input: String, _: Int -> input.length }
