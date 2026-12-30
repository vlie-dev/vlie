//! tests: J06005 super-call-through-shadowing-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=facd6a9875a38c2f
// A nested class's `extends Base<String>` names its enclosing class's member
// type `Defs.Base`, which shadows the package's `Base` (JLS 6.4.1), so
// `super.setService(...)` reaches `Defs.Base`'s method.
// ===== file: p/Base.java =====
package p;

public class Base {
}
// ===== file: p/Defs.java =====
package p;

public final class Defs {
    public static class Base<T> {
        public void setService(T service) {
        }
    }

    public static class Impl extends Base<String> {
        @Override
        public void setService(String service) {
            super.setService(service);
        }
    }
}
