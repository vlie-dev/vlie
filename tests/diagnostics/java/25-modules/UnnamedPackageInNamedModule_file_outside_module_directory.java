//! tests: J25014 package-less-file-outside-module-root
//! verdict: javac 27.0.1.1 reject h=a67116222d43d0bd compiler.err.not.in.module.on.module.source.path@6:1
// ===== file: m/module-info.java =====
module m {}
// ===== file: tool/Helper.java =====
class Helper {}
//~^ J25046 file-outside-every-module-directory
