//! verdict: javac 27.0.1.1 reject h=a71d076ede5cc11f compiler.err.undef.label@2:26
class Foo { void foo() { break missing; } }
                      // ^^^^^^^^^^^^^^ J06002 undefined-break-label
