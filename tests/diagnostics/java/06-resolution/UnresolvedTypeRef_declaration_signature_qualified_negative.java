//! tests: J06007 qualified-declaration-types-that-resolve
//! expect: none
//! verdict: javac 27.0.1.1 accept h=efad8c4a6481330a
// ===== file: p/Outer.java =====
package p;

public class Outer {
    public static class Inner {}
}
// ===== file: p/Base.java =====
package p;

public class Base {
    public static class Inherited {}
}
// ===== file: p/Sub.java =====
package p;

public class Sub extends Base {}
// ===== file: Holder.java =====
class Holder implements java.io.Serializable {
    java.util.List<java.lang.String> names;
    java.util.Map.Entry<String, p.Outer.Inner> entry;
    p.Sub.Inherited inherited;

    <T extends java.lang.Comparable<T>> java.util.Optional<T> pick(p.Outer outer) {
        return java.util.Optional.empty();
    }
}
