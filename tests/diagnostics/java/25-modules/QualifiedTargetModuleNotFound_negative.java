//! tests: J25034 target-module-exists
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4ed0039fccbc0b26
// ===== file: m/p/A.java =====
package p;

public class A {}
// ===== file: n/module-info.java =====
module n { requires m; }
// ===== file: m/module-info.java =====
module m {
    exports p to n, java.sql;
    opens p to java.base;
}
