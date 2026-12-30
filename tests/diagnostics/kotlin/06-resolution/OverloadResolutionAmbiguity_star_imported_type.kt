//! verdict: kotlinc 2.4.20 reject h=fd41e601375a9c7d OVERLOAD_RESOLUTION_AMBIGUITY@31:19 OVERLOAD_RESOLUTION_AMBIGUITY@33:22 OVERLOAD_RESOLUTION_AMBIGUITY@34:15 OVERLOAD_RESOLUTION_AMBIGUITY@35:16 OVERLOAD_RESOLUTION_AMBIGUITY@36:34 OVERLOAD_RESOLUTION_AMBIGUITY@37:10 OVERLOAD_RESOLUTION_AMBIGUITY@38:5 OVERLOAD_RESOLUTION_AMBIGUITY@39:19 OVERLOAD_RESOLUTION_AMBIGUITY@40:18 OVERLOAD_RESOLUTION_AMBIGUITY@41:22 OVERLOAD_RESOLUTION_AMBIGUITY@45:8 OVERLOAD_RESOLUTION_AMBIGUITY@46:22 OVERLOAD_RESOLUTION_AMBIGUITY@50:23 OVERLOAD_RESOLUTION_AMBIGUITY@51:16 OVERLOAD_RESOLUTION_AMBIGUITY@54:15 OVERLOAD_RESOLUTION_AMBIGUITY@56:26 OVERLOAD_RESOLUTION_AMBIGUITY@58:2 OVERLOAD_RESOLUTION_AMBIGUITY@61:21
// Two star imports declare the names, so each use in a type is ambiguous. One
// report stands at the name, or at the first name of a qualified type whose
// nested class both have. The alias of an ambiguous name is declared all the
// same.
// ===== file: a.kt =====
package a

open class Shared {
    class Both
}
class Box<T>
annotation class Marker
typealias Text = String
// ===== file: b.kt =====
package b

open class Shared {
    class Both
}
class Box<T>
annotation class Marker
typealias Text = String
// ===== file: main.kt =====
package app

import a.*
import b.*
import java.util.*

typealias Named = Shared //~ K06008 star-imported-type

fun parameter(value: Shared) {} //~ K06008 star-imported-type
fun result(): Shared? = null //~ K06008 star-imported-type
fun box(value: Box<String>) {} //~ K06008 star-imported-type
fun argument(values: Map<String, Shared>) {} //~ K06008 star-imported-type
fun <T : Shared> bound(value: T) {} //~ K06008 star-imported-type
fun Shared.extension() {} //~ K06008 star-imported-type
fun nested(value: Shared.Both) {} //~ K06008 star-imported-type
fun alias(value: Text) {} //~ K06008 star-imported-type
fun function(value: (Shared) -> Unit) {} //~ K06008 star-imported-type
fun aliased(value: Named) {}

fun tested(value: Any): Any = when (value) {
    is Shared -> 1 //~ K06008 star-imported-type
    else -> value as Shared //~ K06008 star-imported-type
}

fun called() {
    val list = listOf<Shared>() //~ K06008 star-imported-type
    val local: Shared? = null //~ K06008 star-imported-type
}

class Child : Shared() //~ K06008 star-imported-type

val anonymous = object : Shared() {} //~ K06008 star-imported-type

@Marker //~ K06008 star-imported-type
fun marked() {}

class Holder(@field:Marker val value: Int) //~ K06008 star-imported-type

val repaired: a.Shared = a.Shared()
