//! verdict: javac 27.0.1.1 reject h=2f8a485820a9c46d compiler.err.mod.not.allowed.here@2:28
class Foo { transient void f() {} }
         // ^^^^^^^^^ J02010 field-modifier-on-method
