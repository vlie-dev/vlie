// A classpath `getOrDefault(key, default)` takes parameters, so it gives
// `HashMap` no property and the read is no `Int`. kotlinc reports the read
// unresolved; K06004 leaves a classpath receiver's member unreported, and the
// read types as the `Object` an unresolved Kotlin member falls back to (#327).
fun f(m: java.util.HashMap<String, Int>) {
    val s: String = m.orDefault
                 // ^^^^^^^^^^^ K08001
}
