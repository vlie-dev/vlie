//! verdict: javac 27.0.1.1 reject h=05a2ffcb096ccd1d compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@6:11 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.method)@11:10 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@13:9 compiler.err.cant.apply.symbol(compiler.misc.arg.length.mismatch,kindname.constructor)@15:9
class B { void g(int x) {} }
class C2 { C2(int a) {} }
class Box {}
class D extends C2 {
    D() { super(); }
//        ^^^^^^^ J11001 superclass-constructor-too-few-arguments
}
class U {
    void f(B b) {
        b.g();
//      ^^^^^ J11001 receiver-call-too-few-arguments
        new C2(1, "x");
//      ^^^^^^^^^^^^^^ J11001 constructor-too-many-arguments
        new Box(1);
//      ^^^^^^^^^^ J11001 default-constructor-with-arguments
    }
}
