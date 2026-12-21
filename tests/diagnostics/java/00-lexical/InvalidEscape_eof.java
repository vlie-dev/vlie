//! verdict: javac 25.0.5 reject h=5643e9785ab8ee8a compiler.err.illegal.esc.char@2:24
class A { String s = "\p"; }
                  // ^^^^ J00006 unknown-escape-in-string
