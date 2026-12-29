//! verdict: javac 27.0.1.1 reject h=8c645ad02fdb4b4b compiler.err.cyclic.requires@3:21 compiler.err.cyclic.requires@7:33
// ===== file: b/module-info.java =====
module b { requires a; }
// ===== file: c/module-info.java =====
module c { }
// ===== file: a/module-info.java =====
module a { requires c; requires b; }
                             // ^ J25002 requires-beside-the-cycle
