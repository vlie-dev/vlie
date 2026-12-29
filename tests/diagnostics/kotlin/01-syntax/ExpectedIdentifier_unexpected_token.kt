//! verdict: kotlinc 2.4.20 reject h=15e325d05b7a90ed SYNTAX@4:5 FUNCTION_DECLARATION_WITH_NO_NAME@5:1 SYNTAX@5:5 SYNTAX@6:8 SYNTAX@10:9 FUNCTION_DECLARATION_WITH_NO_NAME@11:5 SYNTAX@11:9 SYNTAX@14:9 SYNTAX@15:9 INITIALIZER_TYPE_MISMATCH@17:26
//! tests: K01009 unexpected-token
//! tests: K01009 declaration-after-fault
val 5 = 3 //~ K01009
fun 6() {} //~ K01009
object 7 { //~ K01009
    val inner = 1
}
class Members {
    val 5: Int = 3 //~ K01009
    fun 6() {} //~ K01009
}
fun local() {
    val 5 = 3 //~ K01009
    fun 6() {} //~ K01009
}
fun after() { val x: Int = "" } //~ K08001
