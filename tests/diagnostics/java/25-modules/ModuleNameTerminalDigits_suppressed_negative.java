//! tests: J25017 component-ends-in-digit
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9fb599c7cd816e38
// ===== file: com.app2.core3/com/app/A.java =====
package com.app;

public class A {}
// ===== file: com.app2.core3/module-info.java =====
@SuppressWarnings("module")
module com.app2.core3 {
    exports com.app;
}
