//! verdict: javac 27.0.1.1 reject h=de375cda15679810 compiler.err.cant.resolve.location.args(compiler.misc.location.1,kindname.method)@4:10
class C {
    void f(String s) {
        s.nope();
     // ^^^^^^^^ J06005 method-missing-on-jdk-type
    }
}
