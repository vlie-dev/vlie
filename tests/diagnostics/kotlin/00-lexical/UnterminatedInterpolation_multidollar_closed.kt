//! tests: K00028 multidollar-closed
//! expect: none
//! verdict: kotlinc 2.4.20 accept h=968268b17bd35d28
val foo = 1
val afterLiteralDollar = $$"$$$foo"
val single = $$"$foo is plain, $$foo is not, $${foo + 1} neither"
val dollar = "$"
val price = "$100"
