//! tests: J23001 diamond-of-a-source-thrown-parameter
//! verdict: javac 27.0.1.1 reject h=c3040b377ee06cbc compiler.err.unreported.exception.need.to.catch.or.throw@16:19
// A class of the same compilation is read from source, where only a type
// parameter of the invoked method takes the `throws` bound (JLS 18.1.3), so
// the diamond's `X` is its bound, `Exception`.
class Names {
    interface Op<T, X extends Exception> {
        T call() throws X;
    }

    static <R, X extends Exception> R run(Op<? extends R, X> op) throws X {
        return op.call();
    }

    static String anonymous() {
        return run(new Op<>() { //~ J23001 diamond-of-a-source-thrown-parameter
            @Override
            public String call() {
                return "a";
            }
        });
    }

    static String explicit() {
        return run(new Op<String, RuntimeException>() {
            @Override
            public String call() {
                return "a";
            }
        });
    }
}
