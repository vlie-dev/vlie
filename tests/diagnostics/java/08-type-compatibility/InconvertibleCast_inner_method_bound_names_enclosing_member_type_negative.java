//! tests: J08007 inner-method-bound-names-enclosing-member-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9380ed955b5085b3
// ===== file: p/Bar.java =====
package p;

public final class Bar {}
// ===== file: p/Converter.java =====
package p;

public interface Converter<S, T> {
    T convert(S source);
}
// ===== file: p/ConverterFactory.java =====
package p;

public interface ConverterFactory<S, R> {
    <T extends R> Converter<S, ? extends T> getConverter(Class<T> targetType);
}
// ===== file: p/Factories.java =====
package p;

// The bound `Bar` of the anonymous class's generic method is the enclosing
// class's member `Bar`, which shadows the final class `p.Bar`, so the cast
// to `T` is a downcast from that `Bar`, as in spring's
// ConversionServiceFactoryBeanTests.
class Factories {
    Object factory() {
        return new ConverterFactory<String, Bar>() {
            @Override
            public <T extends Bar> Converter<String, T> getConverter(Class<T> targetType) {
                return new Converter<>() {
                    @SuppressWarnings("unchecked")
                    @Override
                    public T convert(String source) {
                        return (T) new Bar();
                    }
                };
            }
        };
    }

    static class Bar {}
}
