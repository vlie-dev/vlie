//! verdict: javac 27.0.1.1 reject h=6bd11c3d2d345da5 compiler.err.non-static.cant.be.ref(-,kindname.method)@2:41
class A { void m() {} static void f() { m(); } }
                                     // ^^^ J07001 instance-method-in-static-method
