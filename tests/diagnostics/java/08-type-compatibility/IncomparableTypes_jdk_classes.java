//! verdict: javac 27.0.1.1 reject h=f8b541328fcd20b2 compiler.err.incomparable.types@2:53
class T { boolean f(String s, Integer i) { return s == i; } }
                                               // ^^^^^^ J08005 jdk-classes
