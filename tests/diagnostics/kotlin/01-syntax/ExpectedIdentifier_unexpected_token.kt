//! verdict: kotlinc 2.4.20 reject h=5c180208319bfb48 SYNTAX@3:5 FUNCTION_DECLARATION_WITH_NO_NAME@4:1 SYNTAX@4:5 SYNTAX@5:8 SYNTAX@9:9 FUNCTION_DECLARATION_WITH_NO_NAME@10:5 SYNTAX@10:9 SYNTAX@13:9 SYNTAX@14:9
//! tests: K01009 unexpected-token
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
