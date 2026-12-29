//! tests: J25010 valid-implementation
//! expect: none
//! verdict: javac 27.0.1.1 accept h=70ec5757ba25834b
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/p/Impl.java =====
package p; public class Impl implements S {}
// ===== file: m/module-info.java =====
import p.S;
import p.Impl;
module m { exports p; provides S with Impl; }
