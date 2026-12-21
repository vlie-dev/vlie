//! verdict: javac 25.0.5 reject h=75eff16c7171b142 compiler.err.module.name.mismatch@3:19 compiler.err.package.empty.or.not.found@3:47
// ===== file: org.example.core/module-info.java =====
module org.example.other { exports org.example.core; }
    // ^^^ J25006 directory-name-differs
//~^^ J25035
