//! verdict: javac 27.0.1.1 reject h=b71ae66d785d6fa5 compiler.err.duplicate.module@5:1 compiler.err.module.name.mismatch@5:8
// ===== file: a/module-info.java =====
module a {}
// ===== file: b/module-info.java =====
module a {}
//~^ J25036 two-directories-declare-one-module
//~^^ J25006 directory-name-differs
