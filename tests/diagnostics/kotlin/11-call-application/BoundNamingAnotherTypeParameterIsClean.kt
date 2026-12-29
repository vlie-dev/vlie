//! tests: K11003 bound-names-type-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=b9dfef8670c82cb6
class Op<T>

abstract class Expression<T>

abstract class Typed<T> : Expression<T>()

class Column<T> : Typed<T>()

class AnyOf<T> : Expression<T>()

class Rounded<T : Number?>(column: Typed<T>) : Typed<Double?>()

fun <T> anyFrom(values: List<T>): AnyOf<T> = AnyOf()

@JvmName("eqValue")
infix fun <T> Typed<T>.eq(value: T): Op<Boolean> = Op()

@JvmName("eqExpression")
infix fun <T, S1 : T?, S2 : T?> Expression<in S1>.eq(other: Expression<in S2>): Op<Boolean> = Op()

infix fun <T, S : List<T>?> Expression<in S>.within(value: T): Op<Boolean> = Op()

fun nestedCall(column: Column<String>, names: List<String>): Op<Boolean> = column eq anyFrom(names)

fun explicitArguments(column: Column<Double>): Op<Boolean> =
    Rounded(column).eq<Number, Double, Double>(column)

fun nestedBound(column: Column<List<String>?>): Op<Boolean> = column within "a"
