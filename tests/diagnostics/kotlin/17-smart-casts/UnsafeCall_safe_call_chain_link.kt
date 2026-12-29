//! expect: none
//! verdict: kotlinc 2.4.20 accept h=dda765148f859d5f
//! tests: K12004 safe-call-chain-link
// Each link of a safe-call chain `x?.f()?.g(..)` runs only when the links
// before it gave a value, so its arguments and its lambda read `x`, and every
// other receiver on the way, as non-null.
class Node(val next: Node?, val name: String?) {
    fun step(n: Int): Node? = if (n > 0) next else this
}

fun nested(x: List<String>?, y: List<Int>?): String? =
    x?.subList(y?.subList(1, 2)?.get(y.size) ?: 0, y?.get(0) ?: 1)?.get(x.size)

fun long(x: List<String>?): String? =
    x?.subList(0, x.size)?.subList(0, x.size)?.get(x.size)

fun lambda(x: String?): Int? = x?.lowercase()?.let { it.length + x.length }

fun property(n: Node?): CharSequence? = n?.name?.subSequence(0, n.name.length)

fun links(n: Node?): Node? = n?.next?.step(n.next.hashCode())?.step(n.next.hashCode())

fun argumentFact(x: List<String>?, y: String?): String? = x?.subList(0, y!!.length)?.get(y.length)
