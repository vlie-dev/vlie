//! verdict: javac 27.0.1.1 reject h=45a8efb1d28c721c compiler.err.module.name.mismatch@3:11
// ===== file: com.foo/module-info.java =====
module com.bar { }
    // ^^^ J25006 directory-name-differs
