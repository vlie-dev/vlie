//! verdict: kotlinc 2.4.20 reject h=aa00f7ba68ee1518 UNRESOLVED_REFERENCE@6:23
//! tests: K06004 classpath-method-with-parameters-is-no-property
// A classpath `getOrDefault(key, default)` takes parameters, so it gives
// `HashMap` no property, and kotlinc reports the read unresolved.
fun f(m: java.util.HashMap<String, Int>) {
    val s: String = m.orDefault
                 // ^^^^^^^^^^^ K06004
}
