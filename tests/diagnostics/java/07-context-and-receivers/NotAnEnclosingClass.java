//! verdict: javac 25.0.5 reject h=9c89b38f0968ec2c compiler.err.cant.resolve.location(compiler.misc.location,kindname.class)@2:41
class A { class B { Object f() { return Nope.this; } } }
                                     // ^^^^ J06007
