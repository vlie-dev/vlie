//! verdict: javac 27.0.1.1 reject h=695e61386e2863c6 compiler.err.cant.resolve.location(compiler.misc.location,kindname.variable)@2:26 compiler.err.expected@2:31
class Foo { Runnable r = Bar::123; }
                           // ^^^ J01034 number-after-double-colon
//~^^ J06004
