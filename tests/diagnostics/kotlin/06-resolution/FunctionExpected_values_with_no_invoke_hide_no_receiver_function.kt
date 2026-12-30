//! tests: K06007 values-with-no-invoke-hide-no-receiver-function
//! verdict: kotlinc 2.4.20 reject h=8d82e14124a91c15 UNRESOLVED_REFERENCE@22:9 FUNCTION_EXPECTED@28:7
// A value with no `invoke` does not hide a function of its name that an
// implicit receiver declares. Kotlinc 2.4.20 accepts the calls in `q`,
// `local` and `plain`.
package plain
class U { val parameters = mutableListOf<String>() }
class B {
    fun url(block: U.() -> Unit) {}
    fun path(): String = ""
}
fun get(block: B.() -> Unit) {}
fun q(url: String) { get { url { parameters.add("a") } } }
fun local() {
    val url = ""
    get { url { parameters.add("a") } }
}
fun plain(path: Int) { get { path() } }
// No receiver declares a function of the name, so the value is the callee.
fun miss(other: String) {
    get {
        other()
     // ^^^^^^^ K06007
    }
}
class H { val text: String = "" }
fun qualified(h: H) {
    h.text { }
 // ^^^^^^^^^^ K06007
}
