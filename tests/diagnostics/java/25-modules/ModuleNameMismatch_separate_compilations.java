//! test-modules: :b
//! tests: J25036 separate-compilations
//! verdict: javac 27.0.1.1 reject h=24de175edd83da95 compiler.err.module.name.mismatch@9:8
// ===== file: a/module-info.java =====
// MODULE: :a ->
module a {}
// ===== file: b/module-info.java =====
// MODULE: :b ->
module a {} //~ J25006 directory-name-differs
