//! verdict: kotlinc 2.4.20 reject h=5642890f70ec4a8f INITIALIZER_TYPE_MISMATCH@7:19 FUNCTION_CALL_EXPECTED@7:24
//! tests: K06004 classpath-mapped-function-is-no-property
// `ArrayList.isEmpty()` overrides `Collection.isEmpty()`, which Kotlin's
// `Collection` declares as a function, so it gives no property. kotlinc
// reports that a call is expected.
fun g(al: java.util.ArrayList<String>) {
    val s: String = al.isEmpty
                 // ^^^^^^^^^^ K06004
}
