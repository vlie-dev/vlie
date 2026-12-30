//! tests: J25018 opened-package-has-sources
//! expect: none
//! verdict: javac 27.0.1.1 accept h=2959fbce95250486
// ===== file: app/com/app/A.java =====
package com.app;

public class A {}
// ===== file: app/com/app/inner/B.java =====
package com.app.inner;

public class B {}
// ===== file: app/module-info.java =====
module app {
    opens com.app;
    opens com.app.inner to java.base;
}
