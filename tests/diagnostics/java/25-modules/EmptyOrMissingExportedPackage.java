//! verdict: javac 27.0.1.1 reject h=53dd3c96c875dc53 compiler.err.package.empty.or.not.found@9:16
// ===== file: app/com/app/A.java =====
package com.app;

public class A {}
// ===== file: app/module-info.java =====
module app {
    exports com.app;
    exports com.missing;
    //~^ J25035 exported-package-has-no-sources
}
