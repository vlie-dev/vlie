//! verdict: javac 25.0.5 reject h=31d98568259c100a compiler.err.mod.not.allowed.here@2:27
class Foo { volatile void f() {} }
         // ^^^^^^^^ J02010 field-modifier-on-method
