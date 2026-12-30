//! verdict: kotlinc 2.4.20 reject h=78b8ea432f9820d8 MUST_BE_INITIALIZED@3:1 WRONG_NUMBER_OF_TYPE_ARGUMENTS@3:13 SYNTAX@3:17 SYNTAX@3:18 UNINITIALIZED_VARIABLE@4:34 SYNTAX@6:5 SYNTAX@6:6 SYNTAX@6:7 WRONG_NUMBER_OF_TYPE_ARGUMENTS@7:18 CANNOT_INFER_PARAMETER_TYPE@7:34 TOO_MANY_ARGUMENTS@7:38 TOO_MANY_ARGUMENTS@7:41 SYNTAX@8:19 MUST_BE_INITIALIZED@10:1 WRONG_NUMBER_OF_TYPE_ARGUMENTS@10:27 SYNTAX@10:31 SYNTAX@10:32 SYNTAX@11:29 NON_MEMBER_FUNCTION_NO_BODY@12:1 SYNTAX@12:50 SYNTAX@12:52 SYNTAX@12:54 SYNTAX@12:58 FUNCTION_DECLARATION_WITH_NO_NAME@12:58 SYNTAX@13:46 SYNTAX@13:47 SYNTAX@13:48
// The element after a missing comma is still one of the list.
val map: Map<Int String> = emptyMap() //~ K01008 kept-type-argument
val useOfMap: Map<Int, String> = map
class Two<A //~ K01008 kept-parameter-on-next-line
    B>(val a: A, val b: B)
val useOfTwo: Two<Int, String> = Two(1, "")
val function: (Int String) -> Unit = { _, _ -> } //~ K01001 kept-parameter
val useOfFunction: (Int, String) -> Unit = function
val projection: MutableMap<Int out Number>? = null //~ K01008 kept-projection
val contextual: (context(Int String) () -> Unit)? = null //~ K01058 kept-context-type
fun <T, U> constrained(t: T, u: U) where T : Any U : Any {} //~ K01047 kept-constraint
fun indices(table: Array<IntArray>) = table[1 2] //~ K01002 kept-index
fun after() {}
