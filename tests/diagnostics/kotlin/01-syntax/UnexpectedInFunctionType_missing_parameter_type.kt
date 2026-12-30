//! tests: K01058 code-after-the-fault
//! verdict: kotlinc 2.4.20 reject h=587017d0213dcef6 SYNTAX@3:17 SYNTAX@3:17 SYNTAX@5:21 SYNTAX@5:21 SYNTAX@7:18 SYNTAX@7:18
fun leading(f: (, Int) -> Unit) {} //~ K01058 missing-parameter-type

fun doubled(f: (Int,, Int) -> Unit) {} //~ K01058 missing-parameter-type

fun named(f: (x: ) -> Unit) {} //~ K01058 missing-parameter-type
