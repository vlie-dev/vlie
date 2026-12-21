//! verdict: javac 25.0.5 reject h=ba01e5266499ace5 compiler.err.cant.deref@2:41
class T { void f() { boolean b = true; b.hashCode(); } }
                                    // ^^^^^^^^^^^^ J08003 primitive-receiver
