//! verdict: javac 27.0.1.1 reject h=eeaf45121b7f46da compiler.err.static.methods.cannot.be.annotated.with.override@4:5
class A { static void f() {} }
class B extends A {
    @Override static void f() {}
//  ^^^^^^^^^ J13014 override-annotation-on-static
}
