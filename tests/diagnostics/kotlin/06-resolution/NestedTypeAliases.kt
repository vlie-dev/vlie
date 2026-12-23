//! verdict: kotlinc 2.4.20 reject h=e79e3606109aeb9b UNRESOLVED_REFERENCE@33:14 UNRESOLVED_REFERENCE@43:16 UNRESOLVED_REFERENCE@67:22 UNRESOLVED_REFERENCE@68:23
package aliases

import aliases.Registry.Names
import aliases.Registry.Names as Labels
import aliases.Holder.*

object Registry {
    typealias Names = List<String>
    typealias Entry = Pair<String, Int>

    fun entry(name: String): Entry = Entry(name, 1)
}

open class Holder {
    typealias Code = Int
    typealias Box<T> = List<T>
    typealias Callback = (Code) -> Unit

    val code: Code = 1
    fun boxed(): Box<Code> = listOf(code)
    fun run(callback: Callback) = callback(code)

    companion object {
        typealias Shared = String
    }

    val shared: Shared = "text"
}

class Child : Holder() {
    val inherited: Code = 2
    val own: Shared = "text" //~ K06001 alias-of-the-superclass-companion
}

interface Source {
    typealias Item = String

    val item: Item
}

class Reader(override val item: String) : Source {
    val other: Item = item //~ K06001 alias-of-an-interface
}

class Shadowed {
    class Name

    class Inner {
        typealias Name = String

        val name: Name = "text"
        fun local(value: Name): Name {
            val copy: Name = value
            return copy
        }
    }

    val name: Name = Name()
}

val names: Names = listOf("a")
val labels: Labels = names
val starred: Box<Code> = listOf(1)
val entry: Registry.Entry = Registry.Entry("a", 1)
val total: Int = Registry.entry("a").second + entry.second
val inherited: Child.Code = 1 //~ K06001 alias-through-a-subclass
val missing: Registry.Missing = 1 //~ K06001 missing-alias
