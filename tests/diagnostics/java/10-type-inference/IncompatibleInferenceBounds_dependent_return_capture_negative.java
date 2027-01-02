//! expect: none
//! varies: a return capture bounds a sibling type argument, including recursive and mixed bounds
//! verdict: javac 27.0.1.1 accept h=e5da1607faeaa93a
class DependentReturnCapture {
    interface View<T> {}
    static class Pair<A, B extends A> implements View<B> {}
    static native <T> Pair<T, ?> pair();

    static class Recursive<A, B extends Comparable<B>> {}
    static native <T> Recursive<T, ?> recursive();

    static class Mixed<A, B extends Comparable<A> & Runnable> {}
    static native <T> Mixed<T, ?> mixed();

    static void use() {
        View<? extends Number> number = pair();
        Recursive<?, ? extends Comparable<?>> recursive = recursive();
        Mixed<?, ? extends Comparable<String>> mixed = mixed();
    }
}
