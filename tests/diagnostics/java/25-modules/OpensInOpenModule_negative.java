//! tests: J25026 opens-in-normal-module
//! tests: J25027 transitive-java-base
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1adc7da4cfa8aff4
// ===== file: m/q/C.java =====
package q; public class C {}
// ===== file: m/module-info.java =====
module m {
    opens q;
    requires transitive java.base;
}
