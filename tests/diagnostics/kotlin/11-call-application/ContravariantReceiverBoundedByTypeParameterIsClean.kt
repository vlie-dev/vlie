//! tests: K11003 bound-names-type-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=199a82f5995102fe
class Op<T>
class EntityID<T : Any>(val value: T)
abstract class Expression<T>
abstract class ExpressionWithColumnType<T> : Expression<T>()
class Column<T> : ExpressionWithColumnType<T>()

@JvmName("eqValue")
infix fun <T> ExpressionWithColumnType<T>.eq(t: T): Op<Boolean> = Op()

@JvmName("eqExpression")
infix fun <T, S1 : T?, S2 : T?> Expression<in S1>.eq(other: Expression<in S2>): Op<Boolean> = Op()

@JvmName("eqEntityIDValue")
infix fun <T : Any, E : EntityID<T>?, V : T?> ExpressionWithColumnType<E>.eq(t: V): Op<Boolean> = Op()

@JvmName("eqEntityIDExpression")
infix fun <T : Any, E : EntityID<T>?, V : T?> ExpressionWithColumnType<E>.eq(other: Expression<V>): Op<Boolean> = Op()

@JvmName("eqExpressionEntityID")
infix fun <T : Any, V : T?, E : EntityID<T>?> Expression<V>.eq(other: ExpressionWithColumnType<E>): Op<Boolean> = Op()

fun sameType(a: Column<String>, b: Column<String>): Op<Boolean> = a eq b

fun nullableArgument(a: Column<String>, b: Column<String?>): Op<Boolean> = a eq b

fun nullableReceiver(a: Column<String?>, b: Column<String>): Op<Boolean> = a eq b

fun supertypeArgument(a: Column<String>, b: Expression<String>): Op<Boolean> = a eq b
