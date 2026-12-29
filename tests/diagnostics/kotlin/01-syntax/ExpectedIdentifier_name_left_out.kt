//! verdict: kotlinc 2.4.20 reject h=7aa9998837263e3e SYNTAX@3:4 SYNTAX@4:7 FUNCTION_DECLARATION_WITH_NO_NAME@7:1 SYNTAX@7:4
//! tests: K01009 name-left-out
val = 3 //~ K01009
object { //~ K01009
    val inner = 1
}
fun { //~ K01009
}
