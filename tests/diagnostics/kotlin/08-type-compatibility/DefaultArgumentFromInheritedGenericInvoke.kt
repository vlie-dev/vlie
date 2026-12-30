//! tests: K08001 default-argument-from-inherited-generic-invoke
//! verdict: kotlinc 2.4.20 accept h=3bd817d3dedc0190
//! expect: none
// ===== file: key/Key.kt =====
package key
class Env
class Label(val text: String)
fun interface Reader<in E, out V> : (E) -> V {
    override fun invoke(env: E): V
}
interface Writer<in V, in E> {
    operator fun <R : E> invoke(value: V, target: R): R
}
interface Both<in E, V> : Reader<E, V>, Writer<V, E>
open class Key<in E, V>(val get: (E) -> V) : Both<E, V> {
    override fun invoke(env: E): V = get(env)
    override fun <R : E> invoke(value: V, target: R): R = target
}
class Spec<E, V>(val get: (E) -> V) {
    fun default(value: V): Key<E, V> = Key { value }
    fun default(value: Reader<E, V>): Key<E, V> = Key(value)
}
val label = Spec<Env, Label> { Label("x") }.default(Label("y"))
// ===== file: use/Use.kt =====
package use
import key.*
fun extract(env: Env, value: Label = label(env)): Label = value
fun extractExplicit(env: Env, value: Label = label.invoke(env)): Label = value
fun local(env: Env): Label {
    val value: Label = label(env)
    return value
}
