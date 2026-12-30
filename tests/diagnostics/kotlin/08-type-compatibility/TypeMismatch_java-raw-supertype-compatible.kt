//! verdict: kotlinc 2.4.20 accept h=0e567eeffec4e90c
//! tests: K08001 java-raw-supertype-compatible
//! tests: K08001 java-raw-supertype-keeps-its-clause-arguments
//! expect: none
// Kotlin has no raw type: a Java class below a raw supertype still has the
// arguments the classes above it give their supertypes.
// ===== file: Chain.java =====
public class Chain {
    public static class Scale<T> { public T get() { return null; } }
    public static class Fixed extends Scale<String> {}
    public static class Between<X> extends Fixed {}
    public static class Child extends Between {}
    public static class Wide<X> extends Scale<String> {}
    public static class Leaf extends Wide {}
    public static Wide wide() { return null; }
}

// ===== file: Use.kt =====
fun use(child: Chain.Child, leaf: Chain.Leaf) {
    val a: String? = child.get()
    val b: String? = leaf.get()
    val c: String? = Chain.wide()!!.get()
}
