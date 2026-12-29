//! verdict: kotlinc 2.4.20 reject h=4cebff83bdfdfa96 SMARTCAST_IMPOSSIBLE@37:13 SMARTCAST_IMPOSSIBLE@38:17 SMARTCAST_IMPOSSIBLE@39:18 SMARTCAST_IMPOSSIBLE@40:17 SMARTCAST_IMPOSSIBLE@41:23 SMARTCAST_IMPOSSIBLE@47:17 SMARTCAST_IMPOSSIBLE@48:21 SMARTCAST_IMPOSSIBLE@49:27 SMARTCAST_IMPOSSIBLE@50:26 SMARTCAST_IMPOSSIBLE@58:45
// No function in scope takes the declared, nullable type of the argument, so
// each call needs the smart cast that a property of another module can't have.
import kotlin.reflect.KClassifier
import kotlin.reflect.KParameter

class Box<T>(val value: T) {
    fun put(next: T) {
        println(next)
    }

    fun definite(next: T & Any) {
        println(next)
    }
}

fun <T> free(value: T) {
    println(value)
}

fun <T : Any> bounded(value: T) {
    println(value)
}

fun <T> exact(list: MutableList<T>, value: T) {
    list.add(value)
}

fun members(
    parameter: KParameter,
    map: MutableMap<KClassifier, Int>,
    list: MutableList<KClassifier>,
    box: Box<KClassifier>,
    open: Box<KClassifier?>,
) {
    if (parameter.type.classifier != null) {
        map[parameter.type.classifier] = 1 //~ K17007 argument-needs-smartcast
        map.put(parameter.type.classifier, 1) //~ K17007 argument-needs-smartcast
        list.add(parameter.type.classifier) //~ K17007 argument-needs-smartcast
        box.put(parameter.type.classifier) //~ K17007 argument-needs-smartcast
        open.definite(parameter.type.classifier) //~ K17007 argument-needs-smartcast
    }
}

fun typeParameters(parameter: KParameter, list: MutableList<KClassifier>) {
    if (parameter.type.classifier != null) {
        bounded(parameter.type.classifier) //~ K17007 argument-needs-smartcast
        exact(list, parameter.type.classifier) //~ K17007 argument-needs-smartcast
        free<KClassifier>(parameter.type.classifier) //~ K17007 argument-needs-smartcast
        Box<KClassifier>(parameter.type.classifier) //~ K17007 argument-needs-smartcast
    }
}

open class Named<T>(val label: T)

fun superclass(parameter: KParameter) {
    if (parameter.type.classifier != null) {
        println(object : Named<KClassifier>(parameter.type.classifier) {}) //~ K17007 argument-needs-smartcast
    }
}
