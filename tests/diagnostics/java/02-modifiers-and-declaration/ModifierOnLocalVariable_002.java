//! verdict: javac 25.0.5 reject h=cddcfb0ef474ef53 compiler.err.illegal.start.of.expr@2:26 compiler.err.class.method.or.field.expected@2:47
class Foo { void f() { { private int x = 0; } } }
                      // ^^^^^^^ J02011 access-modifier-on-local
