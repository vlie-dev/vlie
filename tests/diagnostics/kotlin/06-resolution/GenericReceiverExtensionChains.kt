//! tests: K06011 generic-receiver-extension-chains
//! verdict: kotlinc 2.4.20 accept h=a22d831cd8883a0d
//! expect: none
interface Value<P> { val value: P }
interface Factory<V : Value<P>, P> {
    fun create(value: P): V
    fun unwrap(value: V): P
}
class Spec<T> {
    fun <U> map(read: (T) -> U, write: (U) -> T): Spec<U> = Spec()
}
class Attribute {
    companion object
}
fun Attribute.Companion.integers(): Spec<Set<Int>> = Spec()
fun <P : Number, V : Value<P>> Spec<Set<P>>.convert(factory: Factory<V, P>) =
    map({ it.map(factory::create).toSet() }, { it.map(factory::unwrap).toSet() })
fun <V : Value<Int>> Attribute.Companion.integers(factory: Factory<V, Int>) =
    integers().convert(factory)
fun <P : Number, V : Value<P>> direct(spec: Spec<Set<P>>, factory: Factory<V, P>) =
    spec.convert(factory)

typealias Item = Map<String, Int>
class Key(val name: String)
fun Item.removeKeys(vararg keys: Key): Item = minus(keys.map { it.name })
fun Item.matches(other: Item): Boolean = toList().containsAll(other.toList())

sealed interface Outcome<out V, out E>
class Accepted<V>(val value: V) : Outcome<V, Nothing>
class Rejected<E>(val error: E) : Outcome<Nothing, E>
typealias Result<V, E> = Outcome<V, E>
class Failure
abstract class Action<R : Any>
class Read : Action<String>()
interface Client {
    operator fun <R : Any> invoke(action: Action<R>): Result<R, Failure>
}
fun <V, E> Result<V, E>.successValue(check: (V) -> Unit = {}): V = when (this) {
    is Accepted -> value.also(check)
    is Rejected -> error("failure")
}
fun read(client: Client): String = client(Read()).successValue()
