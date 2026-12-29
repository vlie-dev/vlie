//! verdict: javac 27.0.1.1 reject h=980158d93f0ab857 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:32 compiler.err.expected@2:33
class Foo { void bar() { final x = 5; } }
                            // ^ J01054 final-local-without-type
