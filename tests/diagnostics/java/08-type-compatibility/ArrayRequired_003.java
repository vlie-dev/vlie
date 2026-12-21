//! verdict: javac 25.0.5 reject h=c07345bdfa74e71d compiler.err.array.req.but.found@2:50
class T { void f() { double d = 1.0; double e = d[2]; } }
                                             // ^^^^ J08004 primitive-indexed
