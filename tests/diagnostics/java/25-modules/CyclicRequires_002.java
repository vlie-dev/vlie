//! verdict: javac 27.0.1.1 reject h=e84216d230c9a17c compiler.err.cyclic.requires@3:21 compiler.err.cyclic.requires@5:21 compiler.err.cyclic.requires@7:21
// ===== file: a/module-info.java =====
module a { requires b; }
// ===== file: b/module-info.java =====
module b { requires c; }
// ===== file: c/module-info.java =====
module c { requires a; }
                 // ^ J25002 three-module-cycle
