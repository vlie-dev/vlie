//! tests: J30002 explicit-type-arguments-select-another-overload
//! expect: none
//! xlint: deprecation
//! verdict: javac 27.0.1.1 accept h=f511b4e506f66909
// ===== file: p/Matchers.java =====
package p;

public class Matchers {
    public static <T> T is(T value) {
        return value;
    }

    @Deprecated
    public static <T> T is(Class<T> type) {
        return null;
    }

    public <T> T has(T value) {
        return value;
    }

    @Deprecated
    public <T> T has(Class<T> type) {
        return null;
    }
}
// ===== file: p/Use.java =====
package p;

class Use<T> extends Matchers {
    Class<T> own;

    void run(Matchers matchers, Class<?> type) {
        Class<?> f = Matchers.<Class<?>>is(own);
        Class<?> a = Matchers.<Class<?>>is(Void.class);
        Class<?> e = Matchers.<Class<?>>is(type);
        Object b = Matchers.<Object>is(String.class);
        Class<?> c = matchers.<Class<?>>has(Void.class);
        Class<?> d = this.<Class<?>>has(Void.class);
    }
}
