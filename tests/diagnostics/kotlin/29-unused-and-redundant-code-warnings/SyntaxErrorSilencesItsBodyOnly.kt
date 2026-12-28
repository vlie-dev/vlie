//! tests: K29001 recovery-in-body
//! tests: K29002 recovery-in-body
//! tests: K29003 recovery-in-body
//! tests: K29004 recovery-in-body
//! options: -Wextra -Xreport-all-warnings
//! at: K01022@18:1
//! verdict: kotlinc 2.4.20 reject h=392cd1581693bfef UNUSED_VARIABLE@11:9 VARIABLE_NEVER_READ@12:9 ASSIGNED_VALUE_IS_NEVER_READ@13:5 VARIABLE_INITIALIZER_IS_REDUNDANT@14:23 UNUSED_VARIABLE@17:9 SYNTAX@17:17 UNUSED_VARIABLE@21:9 CAN_BE_VAL_DELAYED_INITIALIZATION@23:5 VARIABLE_NEVER_READ@23:9 ASSIGNED_VALUE_IS_NEVER_READ@25:5 VARIABLE_INITIALIZER_IS_REDUNDANT@27:23
// A syntax error can lose the reference that reads a local, so the body that
// holds it reports none. Another body still does.
fun broken() {
    val unused = 1
    var written = 1
    written = 2
    var overwritten = 1
    overwritten = 2
    println(overwritten)
    val x: Int =
}

fun clean() {
    val unused = 1
//      ^ K29001 recovery-in-body
    var written: Int
//      ^ K29002 recovery-in-body
    written = 2
//  ^ K29003 recovery-in-body
    var overwritten = 1
//                    ^ K29004 recovery-in-body
    overwritten = 2
    println(overwritten)
}
