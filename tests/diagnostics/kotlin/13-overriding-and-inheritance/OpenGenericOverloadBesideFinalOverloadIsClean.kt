//! tests: K13004 type-parameter-bounds
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=2e54fe9f759a16a5
class EntityID<T : Any>(val value: T)
class Column<T>

abstract class UpdateBuilder {
    open operator fun <S> set(column: Column<S>, value: S) {}

    @JvmName("setWithEntityIdValue")
    operator fun <S : Any> set(column: Column<EntityID<S>>, value: S) {}
}

open class BatchInsertStatement : UpdateBuilder() {
    override operator fun <S> set(column: Column<S>, value: S) {
        super.set(column, value)
    }
}
