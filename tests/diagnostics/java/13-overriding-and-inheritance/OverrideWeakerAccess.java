//! verdict: javac 27.0.1.1 reject h=7624f4ecdaea546b compiler.err.override.weaker.access(compiler.misc.cant.override,-)@2:67
class A { public void f() {} } class B extends A { protected void f() {} }
                                                               // ^ J13005 public-to-protected
