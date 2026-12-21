//! verdict: javac 25.0.5 reject h=30c132f7573851e6 compiler.err.illegal.esc.char@2:22
class A { char c = '\z'; }
                // ^^^^ J00006 unknown-escape-in-char-literal
