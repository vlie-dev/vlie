//! verdict: javac 27.0.1.1 reject h=8cd0d5b32a8a27cf compiler.err.module.not.found@4:32
// ===== file: app/module-info.java =====
module app {
    requires transitive missing.lib;
    //~^ J25001 requires-unknown-module
}
