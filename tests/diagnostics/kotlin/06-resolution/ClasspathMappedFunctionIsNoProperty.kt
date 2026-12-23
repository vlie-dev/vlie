// `ArrayList.isEmpty()` overrides `Collection.isEmpty()`, which Kotlin's
// `Collection` declares as a function, so it gives no property. kotlinc
// reports that a call is expected.
fun g(al: java.util.ArrayList<String>) {
    val s: String = al.isEmpty
                 // ^^^^^^^^^^ K06004
}
