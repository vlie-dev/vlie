//! verdict: kotlinc 2.4.20 reject h=b1a1984d3e420283 SYNTAX@2:16 SYNTAX@3:17 SYNTAX@3:18
val empty = "${}" //~ K01037 missing-expression
val closed = "${)}" //~ K01037 missing-expression
