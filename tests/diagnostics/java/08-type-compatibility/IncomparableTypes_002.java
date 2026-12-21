//! verdict: javac 25.0.5 reject h=f6e267a9518f2f59 compiler.err.incomparable.types@2:64
class C {} class D {} class T { boolean g(C c, D d) { return c != d; } }
                                                          // ^^^^^^ J08005 unrelated-classes
