//! verdict: javac 27.0.1.1 reject h=cb2e1c48e41e81af compiler.err.override.meth(compiler.misc.cant.override,-)@4:10 compiler.err.override.static(compiler.misc.cant.override,-)@6:17
class A { static void s() {} void i() {} }
class B extends A {
    void s() {}
//       ^ J13013 instance-overrides-static
    static void i() {}
//              ^ J13029 static-hides-instance
}
