//! tests: K01027 code-after-the-fault
//! tests: K01029 code-after-the-fault
//! tests: K01030 code-after-the-fault
//! tests: K01038 code-after-the-fault
//! tests: K01048 code-after-the-fault
//! tests: K01049 code-after-the-fault
//! tests: K01058 code-after-the-fault
//! tests: K01069 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=eb9d8878df2251db SYNTAX@12:44 UNRESOLVED_REFERENCE@13:41 SYNTAX@13:43 SYNTAX@13:44 SYNTAX@14:22 NONE_APPLICABLE@15:30 SYNTAX@15:41 SYNTAX@15:43 SYNTAX@15:43 MUST_BE_INITIALIZED@16:1 WRONG_NUMBER_OF_TYPE_ARGUMENTS@16:23 SYNTAX@16:27 SYNTAX@16:28 SYNTAX@17:24 SYNTAX@17:25 SYNTAX@18:24 SYNTAX@19:39 SYNTAX@19:41 SYNTAX@19:43 INITIALIZER_REQUIRED_FOR_DESTRUCTURING_DECLARATION@20:40 SYNTAX@20:47 SYNTAX@20:48 UNRESOLVED_REFERENCE@21:30 SYNTAX@21:33 SYNTAX@21:34 UNRESOLVED_REFERENCE@22:26 SYNTAX@22:27 SYNTAX@24:55 SYNTAX@25:32 SYNTAX@25:32 SYNTAX@26:28 SYNTAX@27:44 SYNTAX@28:43 SYNTAX@30:28 SYNTAX@30:28 SYNTAX@31:39 NO_VALUE_FOR_PARAMETER@32:36 SYNTAX@32:38 SYNTAX@35:19 SYNTAX@39:19
// Two elements of a list without a comma between them, and a comma without an
// element, are errors in every list.
fun arguments(a: Int, b: Int) { arguments(1 2) } //~ K01048 arguments
fun named(a: Int, b: Int) { named(a = 1 b = 2) } //~ K01048 named
fun parameters(a: Int b: Int) { } //~ K01027 parameters
fun indices(a: Array<Int>) { println(a[1 2]) } //~ K01049 indices
val typeArguments: Map<Int String>? = null //~ K01030 type-arguments
class TypeParameters<T U> //~ K01029 type-parameters
val functionType: ((Int String) -> Unit)? = null //~ K01058 function-type
class Constraints<T, U> where T : Any U : Any //~ K01047 constraints
fun destructuring(p: Pair<Int, Int>) { val (a b) = p } //~ K01035 destructuring
val lambdaDestructuring = { (a b): Pair<Int, Int> -> 1 } //~ K01035 lambda-destructuring
val lambdaParameters = { a: Int b: Int -> 1 } //~ K01038 lambda-parameters

fun leadingArgument(a: Int, b: Int) { leadingArgument(, 1) } //~ K01069 leading-argument
fun leadingTypeArgument(a: Map<, Int>) { } //~ K01030 leading-type-argument
class LeadingTypeParameter<, T> //~ K01029 leading-type-parameter
fun leadingEntry(p: Pair<Int, Int>) { val (, b) = p } //~ K01035 leading-entry
fun leadingIndex(a: IntArray) { println(a[, 1]) } //~ K01049 leading-index

fun noTypeArgument(a: List<>) { } //~ K01030 no-type-argument
fun noEntry(p: Pair<Int, Int>) { val () = p } //~ K01035 no-entry
fun noIndex(a: IntArray) { println(a[]) } //~ K01049 no-index
fun after() {}

context(first: Int second: Int) fun contextParameters() {} //~ K01027 context-parameters

class Setter {
    var stored: Int = 1
        set(first second) {} //~ K01027 setter-parameter
}
