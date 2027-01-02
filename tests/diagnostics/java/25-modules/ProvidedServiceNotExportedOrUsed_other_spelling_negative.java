//! tests: J25019 service-used-under-another-spelling
//! expect: none
//! verdict: javac 27.0.1.1 accept h=29613af8e25565e9
// ===== file: m/s/Codec.java =====
package s; public interface Codec {}
// ===== file: m/q/Impl.java =====
package q; public class Impl implements s.Codec {}
// ===== file: m/module-info.java =====
import s.Codec;
module m {
    uses Codec;
    provides s.Codec with q.Impl;
}
