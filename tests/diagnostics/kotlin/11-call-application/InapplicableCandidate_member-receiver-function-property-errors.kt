//! tests: K11003 member-receiver-function-property-errors
//! verdict: kotlinc 2.4.20 reject h=acf59e15bd2b8189 NO_VALUE_FOR_PARAMETER@16:40 ARGUMENT_TYPE_MISMATCH@16:52 CANNOT_INFER_PARAMETER_TYPE@19:5 NONE_APPLICABLE@19:25 CANNOT_INFER_PARAMETER_TYPE@23:5 NONE_APPLICABLE@23:27
//! language-version: 2.0
class Item(val text: String)

class Factory

typealias Receiver = String.(arg: Item) -> String

abstract class Component {
    abstract val receiverFun: Receiver
}

fun String.receiverFun(dep: Factory, arg: Item): String = this

fun noImplicitReceiver(): String = "x".receiverFun(Item("y")) //~ K11002

fun wrongReceiver(component: Component) {
    with(component) { 1.receiverFun(Item("y")) } //~ K11003
}

fun tooManyForBoth(component: Component) {
    with(component) { "x".receiverFun(Factory(), Item("y"), Item("z")) } //~ K11002
}
