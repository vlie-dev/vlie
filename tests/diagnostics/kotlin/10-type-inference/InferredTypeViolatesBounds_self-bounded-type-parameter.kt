//! tests: K10005 self-bounded-type-parameter
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=525e6139a55bdd41
// A bound that names its own variable is met by the class whose supertype
// arguments name the class.
interface Cell<T>
class Leaf : Cell<Leaf>
fun <T : Cell<T>> pick(cell: T): T = cell
fun <T : Comparable<T>> least(a: T, b: T): T = if (a < b) a else b

fun leaf(leaf: Leaf): Leaf = pick(leaf)
fun number(x: Int): Int = least(x, 5)
fun text(s: String): String = least(s, "b")
