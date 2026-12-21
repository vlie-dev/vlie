//! verdict: javac 25.0.5 reject h=3be9282ad702a47e compiler.err.cant.deref@2:39
class T { void f() { double d = 1.0; d.intValue(); } }
                                  // ^^^^^^^^^^^^ J08003 primitive-receiver
