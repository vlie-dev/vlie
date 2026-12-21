//! verdict: javac 25.0.5 reject h=2da81b4d92df502a compiler.err.cant.deref@2:45
class T { void f() { int n = 5; String s = n.toString(); } }
                                        // ^^^^^^^^^^^^ J08003 primitive-receiver
