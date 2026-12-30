//! tests: K06004 pcla-body-receiver-fixation
//! expect: none
//! verdict: kotlinc 2.5.0 accept h=92fb08423bf13686 RETURN_VALUE_NOT_USED_COERCION@16:20 RETURN_VALUE_NOT_USED_COERCION@23:27 RETURN_VALUE_NOT_USED_COERCION@31:33 RETURN_VALUE_NOT_USED_COERCION@74:43 RETURN_VALUE_NOT_USED@83:20 RETURN_VALUE_NOT_USED@84:20
interface Slot<T> {
    fun get(): T
    fun put(value: T)
    fun produce(make: () -> T)
    fun consume(use: (T) -> Unit)
}
fun <T> build(block: Slot<T>.() -> Unit): T = TODO()
class Payload(val text: String)
fun assigned(): Int {
    val result = build {
        var value = get()
        value = Payload("text")
        value.text.length
    }
    return result.text.length
}
fun callbacks(): Int {
    val result = build {
        produce { Payload("text") }
        consume { it.text.length }
    }
    return result.text.length
}
fun <T> withValue(value: T, action: T.() -> Unit) {}
fun related(): Int {
    val result = build {
        put(Payload("text"))
        withValue(get()) { text.length }
    }
    return result.text.length
}
class Indexed {
    operator fun get(index: Int): Int = 0
    operator fun set(index: Int, value: Int) {}
    operator fun invoke(value: Int): Int = value
    operator fun plusAssign(value: Int) {}
}
fun operatorForms() {
    build {
        put(Indexed())
        get()[0] = 1
    }
    build {
        put(Indexed())
        get()[0]
    }
    build {
        put(Indexed())
        get()(0)
    }
    build {
        put(Indexed())
        val value = get()
        value += 1
    }
}

fun <T> collect(block: (Slot<T>) -> Unit): T = TODO()
open class Argument
class Specific : Argument()
class MemberResult(val number: Int)
class ExtensionResult(val text: String)
class Target {
    fun apply(value: Specific): MemberResult = MemberResult(1)
}
fun Target.apply(value: Argument): ExtensionResult = ExtensionResult("text")
fun memberOrExtension() {
    collect { slot ->
        slot.put(Target())
        slot.get().apply(Specific()).number
        slot.get().apply(Argument()).text.length
    }
}
interface Common { val size: Int }
class First(override val size: Int = 1) : Common
class Second(override val size: Int = 2) : Common
fun openValueOperations(): Int {
    val result = collect { slot ->
        slot.put(First())
        slot.get() === First()
        slot.get() == First()
        println("${slot.get()}")
        slot.put(Second())
    }
    return result.size
}
fun takeText(slot: Slot<String>) {}
fun namedBuilderArgument(): Int {
    val a = collect { takeText(slot = it) }
    val b = build { takeText(slot = this) }
    return a.length + b.length
}
