//! verdict: kotlinc 2.4.20 accept h=7dcf32821eaf4713
//! tests: K06001 resolved-types
//! expect: none
class Node(val value: Int, val next: Node?)

typealias Ints = List<Int>

class Container<E> {
    fun store(item: E, tags: Ints, label: String): Boolean {
        return true
    }
}

fun build(): Node? = null
