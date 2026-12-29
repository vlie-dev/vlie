//! tests: J06007 inherited-member-type
//! tests: J06007 member-type-shadows-top-level
//! expect: none
//! verdict: javac 27.0.1.1 accept h=6895639c7d3b60ad
// ===== file: p/X.java =====
package p;
public class X {}
// ===== file: p/Base.java =====
package p;
class Base { static class Inner {} }
// ===== file: p/Sub.java =====
package p;
class Sub extends Base {
    Inner make() { return new Inner(); }
    class X<T> {}
    X<String> f;
    Object g(Object o) { return (X<String>) o; }
}
