//! expect: none
//! verdict: kotlinc 2.5.0 accept h=904e95c55cb917c4
abstract class Base<T : Base<T>>
open class Cmd : Base<Cmd>()
open class Leaf : Cmd()

fun <T : Base<T>> parse(command: T): T = command

fun use(leaf: Leaf): Cmd {
    val r: Cmd = parse(leaf)
    return r
}
