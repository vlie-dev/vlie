//! expect: none
class Node(val value: Int, val next: Node?)

typealias Ints = List<Int>

class Container<E> {
    fun store(item: E, tags: Ints, label: String): Boolean {
        return true
    }
}

fun build(): Node? = null
