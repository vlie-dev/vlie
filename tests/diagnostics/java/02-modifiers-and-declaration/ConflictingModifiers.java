//! verdict: javac 25.0.5 reject h=8e33691888ae1d74 compiler.err.illegal.combination.of.modifiers@2:33
class Foo { public private void f() {} }
                // ^^^^^^^ J02009 two-access-modifiers
