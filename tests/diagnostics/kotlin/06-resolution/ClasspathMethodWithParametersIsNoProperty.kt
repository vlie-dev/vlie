// A classpath `getOrDefault(key, default)` takes parameters, so it gives
// `HashMap` no property, and kotlinc reports the read unresolved.
fun f(m: java.util.HashMap<String, Int>) {
    val s: String = m.orDefault
                 // ^^^^^^^^^^^ K06004
}
