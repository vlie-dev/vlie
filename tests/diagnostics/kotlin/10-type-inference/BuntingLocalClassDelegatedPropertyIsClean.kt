//! expect: none
//! verdict: kotlinc 2.5.0 accept h=0d9b1087ed60ccdf RETURN_VALUE_NOT_USED_COERCION@59:26
// Reproduction for #3207: local classes extending a generic DSL base with
// delegated properties and generic nullable-receiver `use` extension.
import kotlin.reflect.KProperty

interface BuntingFlag<T> {
    operator fun getValue(thisRef: Bunting, property: KProperty<*>): T
}
class OptionFlag<T>(private val value: T) : BuntingFlag<T> {
    override fun getValue(thisRef: Bunting, property: KProperty<*>): T = value
    fun defaultsTo(default: T): OptionFlag<T> = this
    fun required(): OptionFlag<T> = this
    fun int(): OptionFlag<Int?> = OptionFlag(1)
}
class CommandFlag<T : Bunting>(private val fn: BuntingConstructor<T>) : BuntingFlag<T?> {
    override fun getValue(thisRef: Bunting, property: KProperty<*>): T? = fn(thisRef.args)
}
typealias BuntingConstructor<T> = (Array<String>) -> T

open class Bunting(internal val args: Array<String>, private val description: String? = null) {
    fun option(description: String? = null) = OptionFlag<String?>(null)
    fun <T : Bunting> command(fn: BuntingConstructor<T>) = CommandFlag(fn)
}

fun <T : Bunting> T?.use(fn: T.() -> Unit) {
    this?.apply { fn(this) }
}

class BuntingProbe {
    fun nestedLocalCommands() {
        class GrandchildCommand(args: Array<String>) : Bunting(args)
        class Command(args: Array<String>) : Bunting(args) {
            val grandchild by command { GrandchildCommand(it) }
            val otherGrandchild by command { GrandchildCommand(it) }
        }
        class Foo(args: Array<String>) : Bunting(args, "description") {
            val command by command { Command(it) }
            val command2 by command { Command(it) }
        }

        Foo(arrayOf("command")).use {
            command.use {
                grandchild.use {}
                otherGrandchild.use {}
            }
            command2.use {}
        }
    }

    fun localClassImplicitDelegates() {
        class ExtensionFlags(args: Array<String>) : Bunting(args) {
            val intVal by option().int()
            val strVal by option("desc").defaultsTo("foobar")
        }
        ExtensionFlags(arrayOf("--int", "1")).use {
            val i: Int? = intVal
            val s: String? = strVal
            i.hashCode() + s.hashCode()
        }
    }
}
