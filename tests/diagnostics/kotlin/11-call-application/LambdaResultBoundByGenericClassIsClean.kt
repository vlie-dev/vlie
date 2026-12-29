//! tests: K10004 bound-names-type-parameter
//! tests: K10005 bound-names-type-parameter
//! varies: a type parameter is bounded by a class of another one, and the lambda's result is a generic call.
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=6c7fcbefc16cfa1d
open class Insert

class Replace : Insert()

class Upsert(val body: Upsert.(Int) -> Unit) : Insert()

open class Executable<out S : Insert>(val statement: S)

class UpsertExecutable(statement: Upsert) : Executable<Upsert>(statement)

class Builder {
    fun replace(): Replace = Replace()

    fun <E> upsert(vararg keys: String, body: Upsert.(E) -> Unit): Upsert = Upsert { }
}

fun <S> build(body: Builder.() -> S): S = Builder().body()

private fun <E, S1 : Insert, S2 : Executable<S1>> execute(
    data: Iterator<E>,
    body: S1.(E) -> Unit,
    newStatement: () -> S2,
): List<S2> = emptyList()

fun <E> replaceAll(data: Iterator<E>, body: Replace.(E) -> Unit): List<Executable<Replace>> = execute(data, body) {
    val statement = build { replace() }
    Executable(statement)
}

fun <E> upsertAll(data: Iterator<E>, vararg keys: String, body: Upsert.(E) -> Unit): List<Any> = execute(data, body) {
    val statement = build {
        upsert(keys = keys, body)
    }
    UpsertExecutable(statement)
}
