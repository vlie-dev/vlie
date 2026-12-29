//! tests: J08001 explicit-lambda-picks-the-more-specific-function
//! expect: none
//! verdict: javac 27.0.1.1 accept h=fabe270a35f805d5
import java.util.concurrent.CompletableFuture;
import java.util.concurrent.Future;

interface Fn<I, O> {
    O apply(I input);
}

interface AsyncFn<X, V> {
    Future<V> apply(X input);
}

class FnSpy<I, O> implements Fn<I, O> {
    FnSpy(Fn<I, O> delegate) {}

    public O apply(I input) {
        return null;
    }
}

class AsyncFnSpy<X, V> implements AsyncFn<X, V> {
    AsyncFnSpy(AsyncFn<X, V> delegate) {}

    public Future<V> apply(X input) {
        return null;
    }
}

class Spies {
    static <I, O> FnSpy<I, O> spy(Fn<I, O> delegate) {
        return new FnSpy<>(delegate);
    }

    static <X, V> AsyncFnSpy<X, V> spy(AsyncFn<X, V> delegate) {
        return new AsyncFnSpy<>(delegate);
    }

    static void use(String name) {
        AsyncFnSpy<Throwable, Integer> async =
                spy((Throwable t) -> {
                    return CompletableFuture.completedFuture(20);
                });
        FnSpy<Throwable, Integer> plain =
                spy((Throwable t) -> {
                    return 20;
                });
        FnSpy<Throwable, String> named = spy((Throwable t) -> name);
    }
}
