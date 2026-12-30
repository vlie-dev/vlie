//! tests: J25024 distinct-targets
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0ac40c77f46c92d8
// ===== file: n/module-info.java =====
module n {}
// ===== file: o/module-info.java =====
module o {}
// ===== file: m/p/A.java =====
package p; public class A {}
// ===== file: m/module-info.java =====
module m {
    exports p to n, o;
    opens p to n, o;
}
