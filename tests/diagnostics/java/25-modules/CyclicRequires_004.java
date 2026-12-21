//! verdict: javac 25.0.5 reject h=84d55c8f3978ee96 compiler.err.cyclic.requires@3:21
// ===== file: a/module-info.java =====
module a { requires a; }
                 // ^ J25002 requires-itself
