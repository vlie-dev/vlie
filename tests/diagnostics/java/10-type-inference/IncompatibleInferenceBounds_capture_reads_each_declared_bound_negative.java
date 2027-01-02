//! expect: none
//! varies: each bound of the captured parameter is generic, or one of two
//! verdict: javac 27.0.1.1 accept h=3a333a6045432dfe
class DeclaredBounds {
    static class Shape {}
    static class Pair<A, B extends Comparable<String>> {}
    static class Both<A, B extends Runnable & Comparable<String>> {}

    static native <T> Pair<T, ? extends Shape> pair(T first);
    static native <T> Both<T, ? extends Shape> both(T first);
    static native <T> Both<T, ?> star(T first);
    static native <A, R extends Runnable & Comparable<String>> R second(Both<A, R> both);

    static void nested() {
        second(both("a")).run();
    }

    static void assigned() {
        Pair<String, ? extends Comparable<String>> pair = pair("a");
        Both<String, ? extends Comparable<String>> both = both("a");
        Both<String, ? extends Runnable> star = star("a");
        Pair<String, ? extends Shape> shape = pair("a");
    }
}
