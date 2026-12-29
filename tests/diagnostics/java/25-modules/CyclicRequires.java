//! verdict: javac 27.0.1.1 reject h=d981ed3690dfffc3 compiler.err.cyclic.requires@3:21 compiler.err.cyclic.requires@5:21
// ===== file: a/module-info.java =====
module a { requires b; }
// ===== file: b/module-info.java =====
module b { requires a; }
                 // ^ J25002 two-module-cycle
