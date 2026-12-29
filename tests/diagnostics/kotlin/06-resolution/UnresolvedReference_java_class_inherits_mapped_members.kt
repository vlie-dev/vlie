//! tests: K06004 java-class-inherits-mapped-members
//! verdict: kotlinc 2.4.20 reject h=58a6587e8b6dc8fc INITIALIZER_TYPE_MISMATCH@6:22 INITIALIZER_TYPE_MISMATCH@7:24 INITIALIZER_TYPE_MISMATCH@8:22 UNRESOLVED_REFERENCE@9:18 INITIALIZER_TYPE_MISMATCH@14:23
// A Java class that implements a mapped type has the members Kotlin's own
// type declares: `Throwable.message`, `CharSequence.length`, `Map.keys`.
fun read(e: java.io.IOException, b: java.lang.StringBuilder, s: java.util.LinkedHashSet<String>) {
    val message: Int = e.message //~ K08001
    val length: String = b.length //~ K08001
    val size: String = s.size //~ K08001
    val none = s.nothing //~ K06004
}

fun keys(m: java.util.TreeMap<String, Int>) {
    for (key in m.keys) {
        val each: Int = key //~ K08001
    }
}
