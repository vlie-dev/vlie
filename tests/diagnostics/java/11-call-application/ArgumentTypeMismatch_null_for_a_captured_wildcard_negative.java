//! tests: J11003 null-for-a-captured-wildcard
//! expect: none
//! verdict: javac 27.0.1.1 accept h=380d3772e654ac71
interface Sink<T> {
    void accept(T value);

    default Sink<T> andThen(Sink<? super T> after) { return this; }

    static void use(Sink<?> sink, Sink<? extends Number> numbers) {
        sink.andThen(ignored -> {}).accept(null);
        numbers.accept(null);
    }
}
