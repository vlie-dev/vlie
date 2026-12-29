//! tests: K06011 bound-names-type-parameter
//! varies: the receiver's type argument is a star, and the call is an argument of a function value.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=0581bf5fae1d45da
class Op<T>

abstract class Expression<T>

abstract class Typed<T> : Expression<T>()

class Column<T> : Typed<T>()

class Parameter<T>(val value: T) : Expression<T>()

fun <T, S : T?> Typed<in S>.wrap(value: T): Parameter<T> = Parameter(value)

fun compare(
    columns: List<Column<*>>,
    value: Any?,
    operator: (Column<*>, Expression<*>) -> Op<Boolean>,
): Op<Boolean> {
    val single = columns.single()
    return operator(single, single.wrap(value))
}
