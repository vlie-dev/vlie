//! tests: J25029 own-implementation
//! tests: J25030 provider-method
//! tests: J25031 public-constructor
//! tests: J25032 static-member-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d2bb7e1b16c938bb
// ===== file: m/p/Codec.java =====
package p; public interface Codec {}
// ===== file: m/p/Store.java =====
package p; public interface Store {}
// ===== file: m/p/Cache.java =====
package p; public interface Cache {}
// ===== file: m/q/Factory.java =====
package q;
public class Factory {
    Factory(int size) {}
    public static p.Codec provider() { return null; }
}
// ===== file: m/q/Outer.java =====
package q; public class Outer { public static class Nested implements p.Store {} }
// ===== file: m/q/Plain.java =====
package q; public class Plain implements p.Cache { public Plain() {} public Plain(int size) {} }
// ===== file: m/module-info.java =====
module m {
    exports p;
    provides p.Codec with q.Factory;
    provides p.Store with q.Outer.Nested;
    provides p.Cache with q.Plain;
}
