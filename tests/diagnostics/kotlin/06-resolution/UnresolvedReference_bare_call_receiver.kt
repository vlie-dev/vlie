//! tests: K06011 recovery-across-receiver-scopes
//! tests: K06004 bare-call-receiver
//! tests: K06011 bare-call-receiver
//! verdict: kotlinc 2.4.20 reject h=57e19ffa67723e1d UNRESOLVED_REFERENCE@9:5 UNRESOLVED_REFERENCE@10:5 UNRESOLVED_REFERENCE_WRONG_RECEIVER@11:17 UNRESOLVED_REFERENCE_WRONG_RECEIVER@13:18
// A bare call of an extension needs an implicit receiver the extension fits.
fun Int.onInt() = 1
class C { fun only(x: Int) = 1 }
fun f() {
    onInt() //~ K06004
    uppercase() //~ K06004
    with("a") { onInt() } //~ K06011
}
fun String.g() = onInt() //~ K06011
