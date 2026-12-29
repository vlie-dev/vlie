//! tests: K16016 generic-delegate
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=1a0bbc3f9dd80a37
import kotlin.reflect.KProperty

class EntityID<T : Any>(val value: T)
class Column<T>

class Reference<REF : Any, ID : Any, out Target : Entity<ID>>(
    val reference: Column<REF>,
    val factory: EntityClass<ID, Target>,
)

class OptionalReference<REF : Any, ID : Any, out Target : Entity<ID>>(
    val reference: Column<REF?>,
    val factory: EntityClass<ID, Target>,
)

open class Entity<ID : Any>(val id: EntityID<ID>) {
    operator fun <REF : Any, RID : Any, T : Entity<RID>> Reference<REF, RID, T>.getValue(
        o: Entity<ID>,
        desc: KProperty<*>,
    ): T = TODO()

    operator fun <REF : Any, RID : Any, T : Entity<RID>> Reference<REF, RID, T>.setValue(
        o: Entity<ID>,
        desc: KProperty<*>,
        value: T,
    ) {}

    operator fun <REF : Any, RID : Any, T : Entity<RID>> OptionalReference<REF, RID, T>.getValue(
        o: Entity<ID>,
        desc: KProperty<*>,
    ): T? = null

    operator fun <REF : Any, RID : Any, T : Entity<RID>> OptionalReference<REF, RID, T>.setValue(
        o: Entity<ID>,
        desc: KProperty<*>,
        value: T?,
    ) {}
}

abstract class EntityClass<ID : Any, out T : Entity<ID>> {
    private fun <R> registerRefRule(column: Column<*>, ref: () -> R): R = ref()

    infix fun <REF : Any> optionalReferencedOn(column: Column<REF?>) =
        registerRefRule(column) { OptionalReference(column, this) }
}

class Board(id: EntityID<Int>) : Entity<Int>(id) {
    companion object : EntityClass<Int, Board>()
}

object Posts {
    val board = Column<EntityID<Int>?>()
}

class Post(id: EntityID<Long>) : Entity<Long>(id) {
    var board by Board optionalReferencedOn Posts.board
}
