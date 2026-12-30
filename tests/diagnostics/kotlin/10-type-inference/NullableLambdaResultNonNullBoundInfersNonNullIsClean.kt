//! expect: none
//! verdict: kotlinc 2.4.20 accept h=e864cf3c76053714
class Item(val text: String)

fun consumeMapNotNull(input: List<Any>): List<Int> {
    val out = mutableListOf<Int>()
    for (parent in input.mapNotNull { it as? Item }) {
        out.add(parent.text.length)
    }
    return out
}

fun consumeFirstNotNullOf(input: List<Item>): Int =
    input.asSequence()
        .firstNotNullOf { node -> node.text.takeIf { it.isNotEmpty() }?.let { Triple(node, it.length, 1) } }
        .let { (_, len, extra) -> len + extra }

inline fun <K, V : Any> Iterable<K>.associateNonNull(f: (K) -> V?): Map<K, V> = emptyMap()

fun consumeAssociateNonNull(xs: List<String>): List<Char> =
    xs.associateNonNull { s -> s.toList().ifEmpty { null } }
        .flatMap { (_, v) -> v.map { it } }
