//! verdict: javac 25.0.5 reject h=bb9e2b3049af7887 compiler.err.illegal.combination.of.modifiers@2:43
abstract class Foo { abstract native void f(); }
                           // ^^^^^^ J02012 abstract-native-method
