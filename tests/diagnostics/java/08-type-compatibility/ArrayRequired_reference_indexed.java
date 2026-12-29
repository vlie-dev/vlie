//! verdict: javac 27.0.1.1 reject h=b30b97818c636fa5 compiler.err.array.req.but.found@2:40
class T { void f(String s) { char c = s[0]; } }
                                   // ^^^^ J08004 reference-indexed
