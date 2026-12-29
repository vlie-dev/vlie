//! verdict: kotlinc 2.4.20 accept h=6c7eb63fcb62c0c8
//! tests: K17001 argument-takes-declared-type
//! tests: K17005 argument-takes-declared-type
//! tests: K17007 argument-takes-declared-type
//! expect: none
// A call takes an argument by its declared type before it needs a smart cast:
// an extension that accepts null comes before a member that doesn't, and a
// parameter takes null when its type argument does.
import kotlin.reflect.KClassifier
import kotlin.reflect.KParameter

class Box<T>(val value: T) {
    fun put(next: T) {
        println(next)
    }

    fun <R> pair(first: T, second: R) {
        println("$first $second")
    }
}

fun <T> free(value: T): T = value

fun choose(value: Any?): Int = value.hashCode()

fun choose(value: KClassifier): String = value.toString()

fun lookups(
    parameter: KParameter,
    map: Map<KClassifier, Int>,
    list: List<KClassifier>,
) {
    if (parameter.type.classifier != null) {
        println(map[parameter.type.classifier])
        println(map.get(parameter.type.classifier))
        println(map.containsKey(parameter.type.classifier))
        println(list.contains(parameter.type.classifier))
        println(parameter.type.classifier in list)
        println(list.indexOf(parameter.type.classifier))
        with(map) { println(get(parameter.type.classifier)) }
    }
}

fun typeArguments(
    parameter: KParameter,
    box: Box<KClassifier?>,
    names: MutableMap<KClassifier?, Int>,
    all: MutableList<KClassifier?>,
) {
    if (parameter.type.classifier != null) {
        box.put(parameter.type.classifier)
        box.pair(parameter.type.classifier, parameter.type.classifier)
        names[parameter.type.classifier] = 1
        all += parameter.type.classifier
        all.add(parameter.type.classifier)
        free(parameter.type.classifier)
        free<KClassifier?>(parameter.type.classifier)
        Box(parameter.type.classifier)
        Box<KClassifier?>(value = parameter.type.classifier)
        val code: Int = choose(parameter.type.classifier)
        println(code)
    }
}

class Holder(var name: String?)

fun mutableProperty(holder: Holder, counts: Map<String, Int>) {
    if (holder.name != null) {
        println(counts[holder.name])
    }
}

fun capturedLocal(counts: Map<String, Int>, start: String?) {
    var name = start
    val clear = { name = null }
    if (name != null) {
        println(counts[name])
    }
    clear()
}

open class Named<T>(val label: T)

fun superclass(holder: Holder) {
    if (holder.name != null) {
        println(object : Named<String?>(holder.name) {})
        println(object : Exception(holder.name) {})
    }
}
