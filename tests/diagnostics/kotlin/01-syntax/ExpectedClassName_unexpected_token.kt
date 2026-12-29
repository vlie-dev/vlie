//! verdict: kotlinc 2.4.20 reject h=a181d9111f0d2962 SYNTAX@3:7 SYNTAX@6:11 SYNTAX@8:11
//! tests: K01013 unexpected-token
class 5 { //~ K01013
    val inner = 1
}
interface 6 //~ K01013
fun local() {
    class 7 //~ K01013
}
