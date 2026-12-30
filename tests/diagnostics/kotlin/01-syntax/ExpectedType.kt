//! tests: K01010 code-after-the-fault
//! tests: K01023 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=a2c9c642527c2443 SYNTAX@6:22 SYNTAX@6:22 SYNTAX@7:17 SYNTAX@7:17 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@7:18 SYNTAX@8:15 SYNTAX@8:15 SYNTAX@9:26 SYNTAX@9:26 SYNTAX@11:28 SYNTAX@11:28 SYNTAX@13:20 SYNTAX@13:20 SYNTAX@15:37 SYNTAX@15:37 SYNTAX@16:48 SYNTAX@16:48 SYNTAX@17:36 SYNTAX@17:36 SYNTAX@18:19 SYNTAX@18:19 SYNTAX@19:35 SYNTAX@19:35 SYNTAX@20:12 SYNTAX@20:12 SYNTAX@22:27 SYNTAX@22:27 SYNTAX@23:22 SYNTAX@23:22 NO_RETURN_IN_FUNCTION_WITH_BLOCK_BODY@23:25 SYNTAX@24:20 SYNTAX@24:20 SYNTAX@25:24 SYNTAX@25:24
// Every `:` that takes a type reports a missing one, and a token in its place
// is skipped.
fun parameter(value: ) {} //~ K01010 parameter
fun returned(): {} //~ K01010 returned
val property: = 1 //~ K01010 property
class Constructor(val x: ) //~ K01010 constructor
class Accessors {
    val getter: Int get(): = 1 //~ K01010 getter-type
    var setter: Int = 1
        set(value: ) {} //~ K01010 setter-parameter
}
fun loop(list: List<Int>) { for (x: in list) {} } //~ K01010 loop
fun destructuring(p: Pair<Int, Int>) { val (a: , b) = p } //~ K01010 destructuring
fun subject(x: Any) { when (val y: = x) { else -> {} } } //~ K01010 subject
val lambda = { x: -> 1 } //~ K01010 lambda
fun catching() { try {} catch (e: ) {} } //~ K01010 catching
context(a: ) fun context() {} //~ K01010 context

fun strayParameter(value: 1) {} //~ K01023 stray-parameter
fun strayReturned(): 1 {} //~ K01023 stray-returned
val strayProperty: 1 = 1 //~ K01023 stray-property
typealias StrayAlias = 1 //~ K01023 stray-alias
fun after() {}
