//! tests: J25017 component-ends-in-digit
//! verdict: javac 27.0.1.1 accept h=edb40066d2ce8108 compiler.warn.poor.choice.for.module.name@8:11 compiler.warn.poor.choice.for.module.name@8:16
// ===== file: com.app2.core3/com/app/A.java =====
package com.app;

public class A {}
// ===== file: com.app2.core3/module-info.java =====
module com.app2.core3 {
//~^ J25017 component-ends-in-digit
//~^^ J25017 component-ends-in-digit
    exports com.app;
}
