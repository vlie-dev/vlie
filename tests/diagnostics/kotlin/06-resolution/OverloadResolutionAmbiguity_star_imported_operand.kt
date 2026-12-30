//! verdict: kotlinc 2.4.20 reject h=3758a4b82329fcc2 OVERLOAD_RESOLUTION_AMBIGUITY@22:24 OVERLOAD_RESOLUTION_AMBIGUITY@23:5 UNRESOLVED_REFERENCE@23:12 OVERLOAD_RESOLUTION_AMBIGUITY@24:15 OVERLOAD_RESOLUTION_AMBIGUITY@25:16 CANNOT_INFER_PARAMETER_TYPE@25:16 ITERATOR_AMBIGUITY@26:21 OVERLOAD_RESOLUTION_AMBIGUITY@26:21 UNRESOLVED_REFERENCE@27:19 OVERLOAD_RESOLUTION_AMBIGUITY@27:20 OVERLOAD_RESOLUTION_AMBIGUITY@28:35 OVERLOAD_RESOLUTION_AMBIGUITY@29:11 CANNOT_INFER_PARAMETER_TYPE@32:17 OVERLOAD_RESOLUTION_AMBIGUITY@32:23 OVERLOAD_RESOLUTION_AMBIGUITY@33:17 OVERLOAD_RESOLUTION_AMBIGUITY@34:16 UNRESOLVED_REFERENCE@34:24 OVERLOAD_RESOLUTION_AMBIGUITY@37:16
// An ambiguous object is one report as an operand, whatever the expression
// around it does with the value.
// ===== file: a.kt =====
package a

object Shared {
    var value = 1
}
// ===== file: b.kt =====
package b

object Shared {
    var value = 1
}
// ===== file: main.kt =====
package app

import a.*
import b.*

fun use(default: Any = Shared) { //~ K06008 star-imported-operand
    Shared.value = 2 //~ K06008 star-imported-operand
    val sum = Shared + 1 //~ K06008 star-imported-operand
    val item = Shared[1] //~ K06008 star-imported-operand
    for (element in Shared) {} //~ K06008 star-imported-operand
    val negated = !Shared //~ K06008 star-imported-operand
    val choice = if (sum == null) Shared else 1 //~ K06008 star-imported-operand
    when (Shared) { //~ K06008 star-imported-operand
        else -> {}
    }
    val block = run { Shared } //~ K06008 star-imported-operand
    val known = Shared!! //~ K06008 star-imported-operand
    val safe = Shared?.value //~ K06008 star-imported-operand
}

fun result() = Shared //~ K06008 star-imported-operand
