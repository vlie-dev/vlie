//! verdict: javac 25.0.5 reject h=b3a09ed365a4edf6 compiler.err.cyclic.requires@3:41 compiler.err.cyclic.requires@5:21
// ===== file: p/module-info.java =====
module p { requires java.base; requires q; }
// ===== file: q/module-info.java =====
module q { requires p; }
                 // ^ J25002 two-module-cycle
