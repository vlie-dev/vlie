//! verdict: kotlinc 2.4.20 reject h=587017d0213dcef6 SYNTAX@2:17 SYNTAX@2:17 SYNTAX@4:21 SYNTAX@4:21 SYNTAX@6:18 SYNTAX@6:18
fun leading(f: (, Int) -> Unit) {} //~ K01058 missing-parameter-type

fun doubled(f: (Int,, Int) -> Unit) {} //~ K01058 missing-parameter-type

fun named(f: (x: ) -> Unit) {} //~ K01058 missing-parameter-type
