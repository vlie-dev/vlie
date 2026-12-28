//! tests: J23001 diamond-of-a-class-file-thrown-parameter
//! expect: none
//! release: 25
//! verdict: javac 25.0.5 accept h=4bda7fe34157887d
// `CallableOp<T, X extends Throwable>` throws its own `X` from `call`. javac
// gives a variable that a class file's member throws the `throws` bound,
// so the diamond infers `RuntimeException` and `call` throws nothing checked.
class Names {
    static final ScopedValue<String> NAME = ScopedValue.newInstance();

    static String anonymous() {
        return ScopedValue.where(NAME, "a").call(new ScopedValue.CallableOp<>() {
            @Override
            public String call() {
                return NAME.get();
            }
        });
    }
}
