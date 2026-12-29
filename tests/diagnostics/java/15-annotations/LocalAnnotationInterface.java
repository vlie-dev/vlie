//! verdict: javac 27.0.1.1 reject h=cea3ef0af9b9d18a compiler.err.annotation.decl.not.allowed.here@4:10
class Host {
    void f() {
        @interface Marker {}
//      ^^^^^^^^^^^^^^^^^ J15009 annotation-interface-in-a-method
    }
}
