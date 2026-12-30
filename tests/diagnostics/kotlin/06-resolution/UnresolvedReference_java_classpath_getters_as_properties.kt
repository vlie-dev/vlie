//! verdict: kotlinc 2.4.20 accept h=176680b53530d2fa
//! tests: K06004 java-classpath-getters-as-properties
//! expect: none
// A classpath instance getter with no parameters is a property, `getName()`
// as `name` and `isDaemon()` as `isDaemon`, and so is a getter of a mapped
// type that Kotlin's own type declares as a property, `getMessage()` as
// `message`, or doesn't declare at all, `getLocalizedMessage()`.
fun ok(t: Thread, f: java.io.File, e: java.lang.IllegalStateException) {
    val name = t.name
    val file = f.name
    val daemon = t.isDaemon
    val message = e.message
    val localized = e.localizedMessage
}
