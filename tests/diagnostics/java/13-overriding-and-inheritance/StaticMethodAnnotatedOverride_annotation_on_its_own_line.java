//! tests: J13014 annotation-on-its-own-line
//! verdict: javac 27.0.1.1 reject h=1f927c92d2d51aaf compiler.err.static.methods.cannot.be.annotated.with.override@6:5
class A { static void f() {} }

class B extends A {
    @Override
//  ^^^^^^^^^ J13014 annotation-on-its-own-line
    static void f() {}
}
