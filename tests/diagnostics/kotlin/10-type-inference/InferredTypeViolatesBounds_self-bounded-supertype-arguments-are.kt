//! verdict: kotlinc 2.4.20 accept h=a8e8562c7df649c3
//! tests: K10005 self-bounded-supertype-arguments-are
//! expect: none
abstract class Base<T : Base<T>>
open class Cmd : Base<Cmd>()
open class Leaf : Cmd()
fun <T : Base<T>> parse(command: T): T = command
fun <T : Comparable<T>> cmp(x: T): T = x
open class N : Comparable<N> { override fun compareTo(other: N) = 0 }
class M : N()
interface Node<T>
class Q : Node<Q>
fun <T : Node<T>> node(x: T): T = x
fun use(leaf: Leaf, cmd: Cmd, m: M, q: Q, i: Int) {
    parse(leaf)
    parse(cmd)
    cmp(m)
    cmp(1)
    cmp(i)
    cmp("")
    node(q)
}
