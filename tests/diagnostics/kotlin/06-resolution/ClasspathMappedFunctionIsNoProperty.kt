// `ArrayList.isEmpty()` overrides `Collection.isEmpty()`, which Kotlin's
// `Collection` declares as a function, so it gives no property and the read
// is no `Boolean`. kotlinc reports that a call is expected, which has no code
// in Vlie's catalog yet, and the read types as the `Object` an unresolved
// Kotlin member falls back to (#327).
fun g(al: java.util.ArrayList<String>) {
    val s: String = al.isEmpty
                 // ^^^^^^^^^^ K08001
}
