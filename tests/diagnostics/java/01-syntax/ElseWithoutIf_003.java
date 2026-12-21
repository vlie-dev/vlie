//! verdict: javac 25.0.5 reject h=90c75f221021460b compiler.err.else.without.if@2:39
class Foo { void f() { while (true) { else {} } } }
                                   // ^^^^ J01071 else-starts-block
