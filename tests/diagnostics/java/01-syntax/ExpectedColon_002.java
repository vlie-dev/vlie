//! verdict: javac 25.0.5 reject h=2e39e8a74ec923f6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:34 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:38 compiler.err.expected@2:39 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:40
class Foo { void bar() { int x = a ? b c; } }
                                   // ^ J01009 missing-conditional-colon
//~^^ J06004
//~^^^ J06004
//~^^^^ J06004
