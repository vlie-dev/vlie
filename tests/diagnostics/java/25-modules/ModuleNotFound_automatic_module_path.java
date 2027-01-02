//! tests: J25001 requires-unknown-module
//! tests: J25001 requires-module-path-module
//! verdict: javac 27.0.1.1 reject h=e7d5f4401e0bfa30 compiler.err.module.not.found@10:14
// ===== file: modulepath/library-1.0/api/Type.java =====
package api;
public class Type {}
// ===== file: app/module-info.java =====
module app {
    requires library;
    requires absent;
    //~^ J25001 requires-unknown-module
}
