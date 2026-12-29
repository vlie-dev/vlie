//! verdict: javac 27.0.1.1 reject h=ad66d8ef1156c2ef compiler.err.illegal.esc.char@2:24
class A { String s = "\q"; }
                  // ^^^^ J00006 unknown-escape-in-string
