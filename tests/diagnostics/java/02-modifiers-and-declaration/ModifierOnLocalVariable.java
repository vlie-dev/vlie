//! verdict: javac 27.0.1.1 reject h=e84343d6fde51802 compiler.err.illegal.start.of.expr@2:26 compiler.err.class.method.or.field.expected@2:46
class Foo { void f() { { public int x = 0; } } }
                      // ^^^^^^ J02011 access-modifier-on-local
