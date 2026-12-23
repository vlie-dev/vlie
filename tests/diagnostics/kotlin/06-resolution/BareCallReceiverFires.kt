//! verdict: kotlinc 2.4.20 reject h=57e19ffa67723e1d UNRESOLVED_REFERENCE@6:5 UNRESOLVED_REFERENCE@7:5 UNRESOLVED_REFERENCE_WRONG_RECEIVER@8:17 UNRESOLVED_REFERENCE_WRONG_RECEIVER@10:18
// A bare call of an extension needs an implicit receiver the extension fits.
fun Int.onInt() = 1
class C { fun only(x: Int) = 1 }
fun f() {
    onInt() //~ K06004
    uppercase() //~ K06004
    with("a") { onInt() } //~ K06011
}
fun String.g() = onInt() //~ K06011
