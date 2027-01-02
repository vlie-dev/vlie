//! options: --limit-modules java.base
//! tests: J25034 target-module-outside-limit-modules
//! expect: none
//! verdict: javac 27.0.1.1 accept h=f8b30e0e70d0349a
// ===== file: m/p/A.java =====
package p;

public class A {}
// ===== file: m/module-info.java =====
module m {
    exports p to java.sql;
    opens p to java.sql;
}
