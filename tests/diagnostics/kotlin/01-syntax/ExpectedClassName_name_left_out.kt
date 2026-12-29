//! verdict: kotlinc 2.4.20 reject h=4e7e2c96196b05b6 SYNTAX@3:6 SYNTAX@6:6
//! tests: K01013 name-left-out
class { //~ K01013
    val inner = 1
}
class //~ K01013
val next = 1
