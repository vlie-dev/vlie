//! verdict: javac 25.0.5 reject h=04dce8130a22b82a compiler.err.illegal.start.of.expr@2:26 compiler.err.class.method.or.field.expected@2:49
class Foo { void f() { { protected int x = 0; } } }
                      // ^^^^^^^^^ J02011 access-modifier-on-local
