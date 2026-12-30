//! tests: J33022 all-module-path-while-compiling-a-named-module
//! options: --add-modules ALL-MODULE-PATH
//! module-source-path: none
//! compilation: J33022
//! verdict: javac 27.0.1.1 reject h=7b3aac4d572b7df9 compiler.err.addmods.all.module.path.invalid@0:0
// ===== file: m/module-info.java =====
module m {
}
