//! verdict: javac 27.0.1.1 reject h=2eb87b5afe55b7f0 compiler.err.service.implementation.must.be.subtype.of.service.interface@9:39
// ===== file: m/p/S.java =====
package p; public interface S {}
// ===== file: m/p/Impl.java =====
package p; public class Impl {}
// ===== file: m/module-info.java =====
import p.S;
import p.Impl;
module m { exports p; provides S with Impl; }
//~^ J25010 implementation-not-a-subtype
