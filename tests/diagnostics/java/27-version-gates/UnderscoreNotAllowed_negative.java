//! tests: J27012 unnamed-variables-in-allowed-positions
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0f4e00c818fd8cd2
class T {
    void f(Object o) {
        int _ = 1;
        try { } catch (RuntimeException _) { }
        Runnable r = () -> { };
        java.util.function.Function<Object, Object> g = _ -> o;
        if (o instanceof String _) { }
    }
}
