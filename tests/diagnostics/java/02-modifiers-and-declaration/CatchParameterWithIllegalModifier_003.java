//! verdict: javac 27.0.1.1 reject h=2c6a9c3f4b5940db compiler.err.mod.not.allowed.here@2:48 compiler.err.mod.not.allowed.here@2:58
class Foo { void f() { try {} catch (transient Exception e) {} } }
                                  // ^^^^^^^^^ J02015 transient-on-catch-parameter
