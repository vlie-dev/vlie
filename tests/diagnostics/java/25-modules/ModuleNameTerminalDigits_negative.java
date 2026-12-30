//! tests: J25017 digit-inside-component
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d5f59d1a92c9fe56
// ===== file: com.v2app.core/com/app/A.java =====
package com.app;

public class A {}
// ===== file: com.v2app.core/module-info.java =====
module com.v2app.core {
    exports com.app;
}
