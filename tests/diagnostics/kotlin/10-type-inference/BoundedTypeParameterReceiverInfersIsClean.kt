//! expect: none
class Res<out V, out E>(val value: V?, val error: E?)

fun <V, E> Iterable<Res<V, E>>.partition(): Pair<List<V>, List<E>> =
    Pair(mapNotNull { it.value }, mapNotNull { it.error })

fun <V, E, R : Res<V, E>> partitionAll(vararg results: R): Pair<List<V>, List<E>> =
    results.asIterable().partition()

fun <V, E, R : Res<V, E>> partitionList(results: List<R>): Pair<List<V>, List<E>> =
    results.partition()
