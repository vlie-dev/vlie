//! verdict: javac 25.0.5 reject h=f5c1a872e12338eb compiler.err.override.meth(compiler.misc.cant.override,-)@2:78
class Base { final int g(int x) { return x; } } class Sub extends Base { int g(int x) { return 0; } }
                                                                          // ^ J13007 final-method
