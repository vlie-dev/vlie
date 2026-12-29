//! verdict: javac 27.0.1.1 reject h=d3876861e8439e47 compiler.err.mod.not.allowed.here@2:45 compiler.err.mod.not.allowed.here@2:55
class Foo { void f() { try {} catch (public Exception e) {} } }
                                  // ^^^^^^ J02015 access-modifier-on-catch-parameter
