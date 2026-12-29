//! tests: J25028 interface-and-class-services
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c75a518db8d6d6cf
// ===== file: m/s/Codec.java =====
package s; public interface Codec {}
// ===== file: m/s/Base.java =====
package s; public abstract class Base {}
// ===== file: m/module-info.java =====
module m {
    exports s;
    uses s.Codec;
    uses s.Base;
}
