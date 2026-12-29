//! tests: K06001 long-type-alias-chain
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=a417e855b50b8643
typealias A0 = List<Int>
typealias A1 = A0
typealias A2 = A1
typealias A3 = A2
typealias A4 = A3
typealias A5 = A4
typealias A6 = A5
typealias A7 = A6
typealias A8 = A7
typealias A9 = A8
typealias A10 = A9
typealias A11 = A10
typealias A12 = A11
typealias A13 = A12
typealias A14 = A13
typealias A15 = A14
typealias A16 = A15
typealias A17 = A16
typealias A18 = A17
typealias A19 = A18
fun size(a: A19): Int = a.size + a.first()
