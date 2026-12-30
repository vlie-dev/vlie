//! tests: J08001 capture-of-raw-declared-bound-to-subtype
//! verdict: javac 27.0.1.1 reject h=e13ab4ed9e7ad481 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@17:43
// The capture of `?` for `T extends Collection` is a `Collection`, which no
// assignment makes a `List`.
import java.util.Collection;
import java.util.List;

@SuppressWarnings("rawtypes")
class Converter<T extends Collection> {
    T read() {
        return null;
    }
}

class Use {
    void m(Converter<?> converter) {
        List<String> list = converter.read();
        //~^ J08001 capture-of-raw-declared-bound-to-subtype
    }
}
