//! verdict: kotlinc 2.4.20 accept h=00bc2ef097d46beb
//! tests: K11003 generic-callback-labeled-return
//! expect: none
sealed interface Outcome<out V, out E>
class Accepted<V>(val value: V) : Outcome<V, Nothing>
class Rejected<E>(val error: E) : Outcome<Nothing, E>
fun <V> V.accepted(): Outcome<V, Nothing> = Accepted(this)
class Input(val key: String)
class Item(val name: String)
class Failure
fun missing(key: String) = Rejected(Failure())
fun <V> render(
    encode: (V) -> String,
    action: Input.() -> Outcome<V, Failure>
): (Input) -> String = { "" }
fun encode(item: Item): String = item.name
fun dispatch(items: Map<String, Item>) = render(::encode) action@{
    val item = items[key] ?: return@action missing(key)
    item.accepted()
}
fun direct(items: Map<String, Item>) = render(::encode) action@{
    if (key.isEmpty()) return@action missing(key)
    Item(key).accepted()
}
