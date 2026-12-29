//! verdict: javac 27.0.1.1 reject h=a0ebeacce1fa0f4f compiler.err.module.not.found.on.module.source.path@3:1
// ===== file: m/extra/module-info.java =====
module m { }
//~^ J25037 descriptor-below-module-directory
