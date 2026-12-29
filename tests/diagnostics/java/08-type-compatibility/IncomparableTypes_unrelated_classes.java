//! verdict: javac 27.0.1.1 reject h=1670e99283ff61db compiler.err.incomparable.types@2:64
class A {} class B {} class T { boolean f(A a, B b) { return a == b; } }
                                                          // ^^^^^^ J08005 unrelated-classes
