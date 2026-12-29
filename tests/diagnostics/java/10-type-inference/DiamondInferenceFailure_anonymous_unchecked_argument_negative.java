//! tests: J10001 anonymous-unchecked-argument
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a331bb3744442389
import java.util.List;
import java.util.function.Supplier;

class AnonymousDiamonds {
    interface Converter<T, R> {
        R convert(T value);
    }

    interface Callback<T> {
        Supplier<T> read(Object source);
    }

    static class ConvertingCallback<T, R> implements Callback<R> {
        ConvertingCallback(Converter<? super T, ? extends R> converter, Callback<T> delegate) {}

        public Supplier<R> read(Object source) {
            return null;
        }
    }

    static class ReadCallback<S, T> implements Callback<T> {
        public Supplier<T> read(Object source) {
            return null;
        }
    }

    static class Both<T> {
        Both(List<T> first, List<T> second) {}
    }

    // Reduced from Spring Data MongoDB's ReactiveMongoTemplate (#3521). The raw
    // delegate needs an unchecked conversion, so the created type is erased.
    @SuppressWarnings({"rawtypes", "unchecked"})
    <S, T> Callback<T> make(Converter<? super S, ? extends T> converter) {
        ReadCallback delegate = new ReadCallback();
        ConvertingCallback<S, T> callback = new ConvertingCallback<>(converter, delegate) {
            @Override
            public Supplier<T> read(Object source) {
                return super.read(source);
            }
        };
        return callback;
    }

    // Without a target, too: the captured argument is no part of the erased type.
    @SuppressWarnings({"rawtypes", "unchecked"})
    void standalone(List<?> captured, List raw) {
        new Both<>(captured, raw) {};
    }
}
