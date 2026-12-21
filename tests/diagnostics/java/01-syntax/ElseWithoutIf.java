//! verdict: javac 25.0.5 reject h=4332cdb0d0d75004 compiler.err.else.without.if@2:24
class Foo { void f() { else { } } }
                    // ^^^^ J01071 else-starts-block
