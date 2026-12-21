//! verdict: javac 25.0.5 reject h=17c430b0dbd9fa85 compiler.err.service.implementation.must.be.subtype.of.service.interface@9:43
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/p/Unrelated.java =====
package p; public class Unrelated {}
// ===== file: m/module-info.java =====
import p.Codec;
import p.Unrelated;
module m { exports p; provides Codec with Unrelated; }
//~^ J25010 implementation-not-a-subtype
