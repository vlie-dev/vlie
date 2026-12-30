//! verdict: kotlinc 2.4.20 reject h=f124b574f5d69a7f SYNTAX@4:22 SYNTAX@4:22 SYNTAX@5:22 SYNTAX@5:22 VALUE_PARAMETER_WITHOUT_EXPLICIT_TYPE@6:19 SYNTAX@6:20
// A `catch` parameter names the type it catches.
fun run() {
    try {} catch (e: ) {} //~ K01010 catch-parameter
    try {} catch (e: ) {} finally {} //~ K01010 catch-parameter
    try {} catch (e) {} //~ K01044 missing-type
}
