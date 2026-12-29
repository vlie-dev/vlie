//! verdict: kotlinc 2.4.20 reject h=1b9a0babf3e67649 INITIALIZER_TYPE_MISMATCH@17:16 INITIALIZER_TYPE_MISMATCH@18:16 INITIALIZER_TYPE_MISMATCH@19:16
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
    val a: Int = child.get() //~ K08001 java-raw-supertype-keeps-its-clause-arguments
    val b: Int = leaf.get() //~ K08001 java-raw-supertype-keeps-its-clause-arguments
    val c: Int = Chain.wide()!!.get() //~ K08001 java-raw-supertype-keeps-its-clause-arguments
}
