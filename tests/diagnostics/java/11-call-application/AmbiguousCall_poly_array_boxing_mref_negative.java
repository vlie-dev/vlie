//! expect: none
//! tests: J11006 strict-phase-wins
//! verdict: javac 27.0.1.1 accept h=0e60d24e0cc84ea4
// Near miss: JLS 4.10.3 array-vs-class reduction, JLS 15.12 standalone generic
// invocations, JLS 15.12.2.2 strict-phase no-boxing, JLS 18.2.1 exact method
// reference return compatibility against array SAM returns, and JLS 4.10.1 /
// 15.12.2.5 primitive widening in functional return specificity.
import java.net.URI;
import java.net.URL;
import java.util.List;
import java.util.function.ToDoubleFunction;
import java.util.function.ToIntFunction;

class PolyArrayBoxingMrefOk {
    // 1. JLS 4.10.3: <T> T[] toArray(...) only matches Object[]/Object/Cloneable/Serializable.
    static void assertArr(Object[] a) {}
    static void assertArr(String s) {}
    static void assertArr(Boolean b) {}
    static void assertArr(Double d) {}

    static void withCommand(String cmd) {}
    static void withCommand(String... cmds) {}

    // 2. JLS 15.12 + 15.12.2.2: non-poly primitive-returning generic call vs <T> / Boolean / Object,
    //    and poly reference-returning generic call vs primitive.
    static <A> boolean isPresent(Class<A> cls) { return cls != null; }
    static void assertVal(boolean b) {}
    static void assertVal(Boolean b) {}
    static <T> void assertVal(T t) {}

    static <T> T getVal() { return null; }
    static void takeVal(int n) {}
    static <U> void takeVal(U u) {}

    // 3. JLS 18.2.1: exact method ref returning URL must not match SAM returning byte[] or String.
    interface Scalar<T> { T value() throws Exception; }
    interface Text { String asString() throws Exception; }
    interface Bytes { byte[] asBytes() throws Exception; }

    static class Input {
        Input(Scalar<URL> s) {}
        Input(Text t) {}
        Input(Bytes b) {}
    }

    // 4. JLS 4.10.1 / 15.12.2.5: int <: double makes ToIntFunction more specific than ToDoubleFunction.
    static void applyFn(ToIntFunction<String> f) {}
    static void applyFn(ToDoubleFunction<String> f) {}

    void test(List<String> list, URI uri) {
        assertArr(list.toArray(new String[0]));
        assertArr(list.toArray(String[]::new));
        withCommand(list.toArray(new String[0]));

        assertVal(isPresent(String.class));
        takeVal(getVal());

        new Input(uri::toURL);

        applyFn(String::length);
    }
}
