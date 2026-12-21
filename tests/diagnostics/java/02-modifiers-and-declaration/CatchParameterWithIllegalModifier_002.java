//! verdict: javac 25.0.5 reject h=72968719b8e038b8 compiler.err.mod.not.allowed.here@2:46 compiler.err.mod.not.allowed.here@2:63
class Foo { void f() { try {} catch (private RuntimeException e) {} } }
                                  // ^^^^^^^ J02015 access-modifier-on-catch-parameter
