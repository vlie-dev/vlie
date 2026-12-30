//! verdict: kotlinc 2.4.20 accept h=968743d006659798
//! tests: K10005 nested-bounded-callback-vararg
//! expect: none
// ===== file: api/Types.kt =====
// MODULE: api
package api
interface Entity
interface Record : Entity {
    fun name(): String
}
interface Binder<in V, in E> {
    infix fun <R : E> bind(value: V): (R) -> R = { it }
}
interface Both<in E, V> : Binder<V, E>
open class Reversible<in E : Any, V> : Both<E, V>
open class Spec<E : Any, V> {
    fun <U> map(read: (V) -> U, write: (U) -> V): Spec<E, U> = Spec()
    fun optional(): Reversible<E, V?> = Reversible()
}
class Label(val value: String)
object SpecObject : Spec<Entity, String>() {
    val mapped = map({ Label(it) }, Label::value).optional()
}
class Other
fun <T : Entity> T.modify(vararg changes: (T) -> T): T = this
fun Other.modify(vararg changes: (Other) -> Other): Other = this
// ===== file: lib/Bindings.kt =====
// MODULE: lib -> api
package lib
import api.*
class TextBinder : Binder<String, Entity>
object Bindings {
    val text = Spec<Entity, String>().optional()
    val mapped = SpecObject.mapped
}
fun createRecord(): Record = error("not implemented")
// ===== file: use/Use.kt =====
// MODULE: app -> lib, api
package use
import api.*
import lib.*
fun check(record: Record, binder: TextBinder): String =
    record.modify(binder bind "a").name()

fun <T : Entity> checkGeneric(entity: T, binder: TextBinder): T =
    entity.modify(binder.bind("a"), binder bind "b")

fun checkInherited(): String = createRecord().modify(Bindings.text bind "a").name()
fun checkTwo(record: Record): Record =
    record.modify(Bindings.text bind "a", Bindings.text bind null)
fun checkMapped(record: Record): Record = record.modify(Bindings.mapped bind Label("x"))
