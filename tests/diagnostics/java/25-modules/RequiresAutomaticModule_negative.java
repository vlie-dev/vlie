//! tests: J25042 requires-explicit-module
//! xlint: requires-automatic
//! expect: none
//! verdict: javac 27.0.1.1 accept h=506e9a7b7146370e
// ===== file: modulepath/lib/module-info.java =====
module lib { exports pl; }
// ===== file: modulepath/lib/pl/L.java =====
package pl;

public class L {}
// ===== file: m/module-info.java =====
module m {
    requires lib;
    requires transitive lib.other;
}
// ===== file: modulepath/other/module-info.java =====
module lib.other {}
