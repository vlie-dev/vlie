//! verdict: javac 25.0.5 reject h=d7a9b0997ce0ce10 compiler.err.override.meth(compiler.misc.cant.override,-)@4:10 compiler.err.override.static(compiler.misc.cant.override,-)@6:17
class A { static void s() {} void i() {} }
class B extends A {
    void s() {}
//       ^ J13013 instance-overrides-static
    static void i() {}
//              ^ J13013 static-hides-instance
}
