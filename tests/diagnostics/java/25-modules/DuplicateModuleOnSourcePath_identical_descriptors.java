//! verdict: javac 27.0.1.1 reject h=5ee05cff3238eecb compiler.err.module.name.mismatch@3:8 compiler.err.duplicate.module@5:1 compiler.err.module.name.mismatch@5:8
// ===== file: m1x/module-info.java =====
module blah {}
// ===== file: m2x/module-info.java =====
module blah {}
//~^ J25036 two-directories-declare-one-module
//~^^ J25006 directory-name-differs
