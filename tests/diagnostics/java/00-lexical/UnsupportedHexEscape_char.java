//! verdict: javac 25.0.5 reject h=97d4fc7dcc5f2f87 compiler.err.illegal.esc.char@2:22
class A { char c = '\x2'; }
                // ^^^^^ J00024 x-in-char-literal
