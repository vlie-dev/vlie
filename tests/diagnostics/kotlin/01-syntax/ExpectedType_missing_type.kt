//! verdict: kotlinc 2.4.20 reject h=47a187ea89de4433 SYNTAX@4:15 SYNTAX@4:15 SYNTAX@6:24 SYNTAX@6:24 SYNTAX@8:19 SYNTAX@8:19 SYNTAX@10:18 SYNTAX@10:18 SYNTAX@12:26 SYNTAX@12:26 SYNTAX@14:19 SYNTAX@14:19 SYNTAX@16:10 SYNTAX@16:10 FUNCTION_DECLARATION_WITH_NO_NAME@18:1 SYNTAX@18:5 SYNTAX@18:5 SYNTAX@18:6 EXTENSION_PROPERTY_MUST_HAVE_ACCESSORS_OR_BE_ABSTRACT@20:1 SYNTAX@20:5 SYNTAX@20:5 SYNTAX@20:6 SYNTAX@20:26 CONTEXT_PARAMETER_WITHOUT_NAME@22:9 SYNTAX@22:9 SYNTAX@22:9 SYNTAX@25:27 SYNTAX@25:27 SYNTAX@27:18 SYNTAX@27:25 SYNTAX@29:20 SYNTAX@29:21 SYNTAX@32:16 SYNTAX@32:16 SYNTAX@33:13 SYNTAX@33:13 SYNTAX@34:13 SYNTAX@34:13 SYNTAX@35:14 SYNTAX@35:14 SYNTAX@36:23 SYNTAX@36:23 SYNTAX@37:27 SYNTAX@37:27
// Each position that requires a type reports the one it lacks once, at the
// token in its place, and that token stays for the construct around it.
val property: = 1 //~ K01010 missing-type

val getter: Int get(): = 1 //~ K01010 missing-type

fun returnType(): = 1 //~ K01010 missing-type

fun parameter(x: ) {} //~ K01010 missing-type

class Constructor(val x: ) //~ K01010 missing-type

typealias Alias = ; //~ K01010 missing-type

fun <T : > bound(x: T) {} //~ K01010 missing-type

fun .receiver() {} //~ K01010 missing-type

val .receiverProperty get() = 1 //~ K01010 missing-type

context(, x: Int) //~ K01010 missing-type
fun contextParameter() {}

val functionResult: () -> = {} //~ K01010 missing-type

val suspendOnly: suspend = {} //~ K01010 missing-type

val parenthesized: () = {} //~ K01010 missing-type

fun locals(xs: List<Pair<Int, Int>>) {
    val local: = 1 //~ K01010 missing-type
    val (a: , b) = xs[0] //~ K01010 missing-type
    for (x: in xs) {} //~ K01010 missing-type
    for ((c: , d) in xs) {} //~ K01010 missing-type
    val lambda = { y: -> y } //~ K01010 missing-type
    val function = fun(y: ) {} //~ K01010 missing-type
}
