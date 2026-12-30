//! verdict: javac 27.0.1.1 reject h=8e33691888ae1d74 compiler.err.illegal.combination.of.modifiers@2:33
class Foo { public private void f() {} }
                // ^^^^^^^ J02009 two-access-modifiers
