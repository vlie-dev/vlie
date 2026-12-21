//! verdict: javac 25.0.5 reject h=a794e48b37e2f337 compiler.err.cant.access(compiler.misc.cant.resolve.modules,-)@0:0 compiler.err.module.name.mismatch@3:1 compiler.err.module.name.mismatch@3:11 compiler.err.unnamed.pkg.not.allowed.named.modules@5:1
// ===== file: m/module-info.java =====
module com.app {}
// ===== file: m/Bar.java =====
public interface Bar {}
//~^ J25014 package-less-file-under-module-root
