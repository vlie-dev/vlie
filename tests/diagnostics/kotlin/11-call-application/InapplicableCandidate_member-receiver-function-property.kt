//! tests: K11003 member-receiver-function-property
//! verdict: kotlinc 2.4.20 accept h=7f2f681ffc4701b6
//! language-version: 2.0
//! expect: none
class Item(val text: String)

class Factory

typealias Receiver = String.(arg: Item) -> String

abstract class Component {
    abstract val receiverFun: Receiver

    fun inside(): String = "x".receiverFun(Item("y"))
}

fun String.receiverFun(dep: Factory, arg: Item): String = this

fun use(component: Component): String = with(component) { "x".receiverFun(Item("y")) }

fun Component.fromExtension(): String = "x".receiverFun(Item("y"))

fun topLevel(): String = "x".receiverFun(Factory(), Item("y"))

fun extensionStillApplies(component: Component): String =
    with(component) { "x".receiverFun(Factory(), Item("y")) }
