//! tests: J06007 type-variable-of-enclosing-inner-method-or-local-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=175af444205594d1
import java.util.HashSet;
import java.util.Set;

interface Converter<S, T> {
    T convert(S source);
}

interface ConverterFactory<S, R> {
    <T extends R> Converter<S, T> getConverter(Class<T> targetType);
}

// spring's `ConversionServiceFactoryBeanTests`: a class declared in a
// generic method of an anonymous class has that method's `T` in scope, and
// `ExtendedBeanInfoTests`: a field of a local `class B<This extends
// B<This>>` casts to its own `This` (JLS 6.3).
class Tests {
    void m() {
        Set<Object> converters = new HashSet<>();
        converters.add(new ConverterFactory<String, Bar>() {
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
        });
    }

    void local() {
        abstract class B<This extends B<This>> {
            @SuppressWarnings("unchecked")
            protected final This instance = (This) this;

            public This self() {
                return (This) this.instance;
            }
        }
        class C extends B<C> {}
    }

    static class Bar {}
}
