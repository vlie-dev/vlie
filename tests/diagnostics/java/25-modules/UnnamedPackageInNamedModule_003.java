//! verdict: javac 25.0.5 reject h=79f109f047aec763 compiler.err.cant.access(compiler.misc.cant.resolve.modules,-)@0:0 compiler.err.module.name.mismatch@3:1 compiler.err.module.name.mismatch@3:8 compiler.err.unnamed.pkg.not.allowed.named.modules@5:1
// ===== file: m/module-info.java =====
module x { requires java.base; }
// ===== file: m/Baz.java =====
enum Baz { A, B }
//~^ J25014 package-less-file-under-module-root
