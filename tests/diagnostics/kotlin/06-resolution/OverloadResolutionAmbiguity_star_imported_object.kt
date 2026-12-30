//! verdict: kotlinc 2.4.20 reject h=c70b06fdd87c56c1 OVERLOAD_RESOLUTION_AMBIGUITY@45:17 OVERLOAD_RESOLUTION_AMBIGUITY@46:18 UNRESOLVED_REFERENCE@46:25 OVERLOAD_RESOLUTION_AMBIGUITY@47:16 UNRESOLVED_REFERENCE@47:23 OVERLOAD_RESOLUTION_AMBIGUITY@48:17 UNRESOLVED_REFERENCE@48:24 OVERLOAD_RESOLUTION_AMBIGUITY@49:19 OVERLOAD_RESOLUTION_AMBIGUITY@50:21 UNRESOLVED_REFERENCE@50:29 OVERLOAD_RESOLUTION_AMBIGUITY@51:21 OVERLOAD_RESOLUTION_AMBIGUITY@52:27 UNRESOLVED_REFERENCE@52:39 NONE_APPLICABLE@53:18 UNRESOLVED_REFERENCE@53:24 OVERLOAD_RESOLUTION_AMBIGUITY@54:10 OVERLOAD_RESOLUTION_AMBIGUITY@55:15 UNRESOLVED_REFERENCE@56:23 UNRESOLVED_REFERENCE@57:19 OVERLOAD_RESOLUTION_AMBIGUITY@60:19
// Two star imports declare the names, so each use as a value, before a dot, and
// before `::` is ambiguous. One report stands at the name, and none at what is
// selected from it. A class without a companion object is no value at all, and a
// call finds no function and no single class.
// ===== file: a.kt =====
package a

object Shared {
    val value = 1
    fun call() = 1
}
class Companioned {
    companion object {
        val value = 1
    }
}
class Plain {
    class Nested
}
// ===== file: b.kt =====
package b

object Shared {
    val value = 1
    fun call() = 1
}
class Companioned {
    companion object {
        val value = 1
    }
}
class Plain {
    class Nested
}
// ===== file: main.kt =====
package app

import a.*
import b.*

fun take(value: Any) {}

fun use() {
    val whole = Shared //~ K06008 star-imported-object
    val member = Shared.value //~ K06008 star-imported-object
    val call = Shared.call() //~ K06008 star-imported-object
    val chain = Shared.value.toString().length //~ K06008 star-imported-object
    val literal = Shared::class //~ K06008 star-imported-object
    val reference = Shared::value //~ K06008 star-imported-object
    val companion = Companioned //~ K06008 star-imported-object
    val companionMember = Companioned.value //~ K06008 star-imported-object
    val nested = Plain.Nested() //~ K06008 star-imported-object
    take(Shared) //~ K06008 star-imported-object
    println("$Shared") //~ K06008 star-imported-object
    val constructed = Plain() //~ K06004 value
    val missing = Missing //~ K06004 value
}

val initializer = Shared //~ K06008 star-imported-object
