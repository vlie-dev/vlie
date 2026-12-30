//! tests: J24010 package-not-exported-to-everyone
//! expect: none
//! xlint: missing-explicit-ctor
//! verdict: javac 27.0.1.1 accept h=474afc42e3e9f52b
// ===== file: m/module-info.java =====
module m {
    exports r to java.base;
}
// ===== file: m/r/Qualified.java =====
package r;

public class Qualified {}
