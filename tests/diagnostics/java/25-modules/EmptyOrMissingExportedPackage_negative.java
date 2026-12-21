//! tests: J25035 exported-package-has-sources
//! expect: none
//! verdict: javac 25.0.5 accept h=ef29a9c0046b0c00
// ===== file: app/com/app/A.java =====
package com.app;

public class A {}
// ===== file: app/com/app/inner/B.java =====
package com.app.inner;

public class B {}
// ===== file: app/module-info.java =====
module app {
    exports com.app;
    exports com.app.inner to java.base;
}
