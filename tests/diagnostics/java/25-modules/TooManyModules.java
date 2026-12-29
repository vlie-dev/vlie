//! module-source-path: none
//! verdict: javac 27.0.1.1 reject h=5bce031c5c2b39d1 compiler.err.too.many.modules@6:1
// ===== file: p1/module-info.java =====
module first {}
// ===== file: p2/module-info.java =====
module second {}
//~^ J25038 two-descriptors-in-one-compilation
