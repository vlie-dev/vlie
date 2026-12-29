//! verdict: javac 27.0.1.1 reject h=d2c4d4d5509cdb8f compiler.err.undef.label@2:26
class Foo { void foo() { continue missing; } }
                      // ^^^^^^^^^^^^^^^^^ J06002 undefined-continue-label
