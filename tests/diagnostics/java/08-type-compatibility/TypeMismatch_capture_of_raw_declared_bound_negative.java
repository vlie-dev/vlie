//! tests: J08001 capture-of-raw-declared-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9f480b67254d1ac3
import java.util.Collection;

// spring's `Jaxb2CollectionHttpMessageConverter<?>`: the capture of `?` for
// `T extends Collection`, a raw bound, is bounded by the raw `Collection`,
// which converts to a `Collection<String>` unchecked (JLS 5.1.10, 5.2), as a
// type variable with that bound does.
@SuppressWarnings("rawtypes")
class Converter<T extends Collection> {
    T read() {
        return null;
    }
}

class Use<T extends Collection> {
    @SuppressWarnings("unchecked")
    void m(Converter<?> converter, T t) {
        Collection<String> result = converter.read();
        Collection<String> direct = t;
        Object plain = converter.read();
    }
}
