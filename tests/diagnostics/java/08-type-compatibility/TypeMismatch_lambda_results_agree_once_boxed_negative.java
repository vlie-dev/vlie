//! tests: J08001 lambda-results-agree-once-boxed
//! expect: none
//! verdict: javac 27.0.1.1 accept h=8d9da231fa88601d
interface Step<A, R> {
    R apply(A a);

    static <A, R> Step<A, R> of(Step<A, R> step) { return step; }
}

class Counter {
    static final Step<Integer, Integer> next = Step.of((Integer row) -> {
        if (row == 0) {
            return row;
        }
        return row + 1;
    });
}
