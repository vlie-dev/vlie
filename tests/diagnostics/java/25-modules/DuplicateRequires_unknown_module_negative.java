//! tests: J25003 unknown-module-twice
//! varies: two `requires` name the unknown module.
//! verdict: javac 27.0.1.1 reject h=d978de06e90dba30 compiler.err.module.not.found@6:21 compiler.err.module.not.found@8:21
// ===== file: m/module-info.java =====
module m {
    requires no.such.module;
    //~^ J25001 requires-unknown-module
    requires no.such.module;
    //~^ J25001 requires-unknown-module
}
