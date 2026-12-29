//! at: K01003@7:10 K01001@15:30 K01028@21:26
//! verdict: kotlinc 2.4.20 reject h=a9607bfa465817d2 SYNTAX@7:10 VAL_REASSIGNMENT@12:5 NON_MEMBER_FUNCTION_NO_BODY@15:1 SYNTAX@15:30 WRONG_MODIFIER_TARGET@16:1 SYNTAX@16:9 SYNTAX@16:12 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@16:13 SYNTAX@16:28 SYNTAX@16:28 SYNTAX@16:29 SYNTAX@16:31 FUNCTION_DECLARATION_WITH_NO_NAME@16:31 VAL_REASSIGNMENT@18:5 SYNTAX@21:26 SYNTAX@22:1 SYNTAX@22:7 SYNTAX@22:24 FUNCTION_DECLARATION_WITH_NO_NAME@22:24 VAL_REASSIGNMENT@25:9
// A list with no `)` ends before the next declaration, which keeps its body.
fun use(a: Int) = a

fun unclosedCall() {
    use(1
}

fun afterCall() {
    val a = 1
    a = 2 //~ K21002 declaration-after-unclosed-list
}

fun unclosedParameters(a: Int
private fun afterParameters() {
    val b = 1
    b = 2 //~ K21002 declaration-after-unclosed-list
}

class Unclosed(val c: Int
class AfterConstructor {
    fun f() {
        val d = 1
        d = 2 //~ K21002 declaration-after-unclosed-list
    }
}
