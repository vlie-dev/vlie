//! verdict: javac 25.0.5 reject h=7d35a7ec766ee380 compiler.err.ref.ambiguous@4:28
class U {
    void f() {
        new StringBuilder().append(null);
//                         ^^^^^^^^^^^^^ J11006 null-to-classpath-overloads
    }
}
