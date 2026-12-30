//! verdict: javac 27.0.1.1 reject h=7a43735f22c01125 compiler.err.array.req.but.found@2:53
class T { void f() { boolean b = true; boolean x = b[0]; } }
                                                // ^^^^ J08004 primitive-indexed
