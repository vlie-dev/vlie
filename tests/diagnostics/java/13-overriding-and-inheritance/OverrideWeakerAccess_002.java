//! verdict: javac 27.0.1.1 reject h=f1042f4873155e57 compiler.err.override.weaker.access(compiler.misc.cant.override,-)@2:62
class A { public void g(int x) {} } class B extends A { void g(int x) {} }
                                                          // ^ J13005 public-to-package-private
