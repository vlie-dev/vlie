//! tests: J25017 component-ends-in-digit
//! expect: none
//! verdict: javac 25.0.5 accept h=c68b02dbb2a1089c
// ===== file: com.app2.core3/com/app/A.java =====
package com.app;

public class A {}
// ===== file: com.app2.core3/module-info.java =====
@SuppressWarnings("mod" + "ule")
module com.app2.core3 {
    exports com.app;
}
