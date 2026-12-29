//! tests: J25018 opened-package-has-no-sources
//! verdict: javac 27.0.1.1 accept h=6f24872fbdf733fc compiler.warn.package.empty.or.not.found@10:14 compiler.warn.package.empty.or.not.found@12:14
// ===== file: app/com/app/A.java =====
package com.app;

public class A {}
// ===== file: app/module-info.java =====
module app {
    opens com.app;
    opens com.missing;
    //~^ J25018 opened-package-has-no-sources
    opens com.gone to java.base;
    //~^ J25018 opened-package-has-no-sources
}
