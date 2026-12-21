//! verdict: javac 25.0.5 reject h=bfa71e9118f6ae39 compiler.err.repeated.modifier@2:19
class Foo { final final void g() {} }
               // ^^^^^ J02008 repeated-on-method
