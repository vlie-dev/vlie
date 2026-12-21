//! verdict: javac 25.0.5 reject h=58f5d0d92e96dae7 compiler.err.incomparable.types@2:64
class P {} class Q {} class T { boolean h(P p, Q q) { return p == q; } }
                                                          // ^^^^^^ J08005 unrelated-classes
