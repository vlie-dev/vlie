//! verdict: javac 25.0.5 reject h=48c2d64d23adf498 compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:32 compiler.err.expected@2:33
class Foo { void baz() { final y; } }
                            // ^ J01054 final-local-without-type
