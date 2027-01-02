//! options: --limit-modules java.base
//! tests: J25001 requires-module-outside-limit-modules
//! verdict: javac 27.0.1.1 reject h=ddf4055249b038c9 compiler.err.module.not.found@7:1
// javac finds a module the limit hides and doesn't resolve it. It reports the
// error at the declaration, so once for all such modules.
// ===== file: m/module-info.java =====
module m {
    requires java.sql;
    //~^ J25001 requires-module-outside-limit-modules
    requires static java.logging;
}
