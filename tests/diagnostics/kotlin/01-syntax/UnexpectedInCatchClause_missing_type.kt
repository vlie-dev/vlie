//! verdict: kotlinc 2.4.20 reject h=970d2bf888729e6d SYNTAX@4:22 SYNTAX@4:22 SYNTAX@5:22 SYNTAX@5:22
// A `catch` parameter names the type it catches.
fun run() {
    try {} catch (e: ) {} //~ K01044 missing-type
    try {} catch (e: ) {} finally {} //~ K01044 missing-type
}
