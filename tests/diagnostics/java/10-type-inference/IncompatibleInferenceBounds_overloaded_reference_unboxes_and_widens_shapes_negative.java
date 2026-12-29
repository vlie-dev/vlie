//! release: 17
//! tests: J10002 overloaded-reference-unboxes-and-widens
//! expect: none
//! verdict: javac 27.0.1.1 accept h=477aa1c475d2bf6c
class Probe {
    interface F<T, R> { R apply(T value); }
    interface Call<A, T, U, R> { R apply(A receiver, T first, U second); }
    static <T, R> R invoke(F<T, R> action, T value) { return null; }
    static <T, R> R wildcard(F<? super T, ? extends R> action, T value) { return null; }
    static <T, U, R> R multi(Call<Probe, T, U, R> action, T first, U second) { return null; }

    static class Box {
        Box(long value) {}
        Box(String value) {}
    }

    Long bound(long value) { return value; }
    Long bound(String value) { return 0L; }
    Long varargs(long... values) { return 0L; }
    Long varargs(String value) { return 0L; }
    Long leading(long timeout, String key) { return timeout; }
    Long leading(double timeout, String key) { return 0L; }
    Long trailing(String key, long count) { return count; }
    Long trailing(String key, String count) { return 0L; }

    Box constructor(Integer value) { return invoke(Box::new, value); }
    Long variableArity(Integer value) { return invoke(this::varargs, value); }
    Long boundWildcard(Integer value) { return wildcard(this::bound, value); }
    Long timeout(int value) { return multi(Probe::leading, value, "key"); }
    Long count(Integer value) { return multi(Probe::trailing, "key", value); }
}
