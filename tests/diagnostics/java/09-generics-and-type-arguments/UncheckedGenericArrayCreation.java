//! tests: J09016 inferred-non-reifiable-element
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=12424dc7830eb35e compiler.warn.unchecked.generic.array.creation@11:13 compiler.warn.unchecked.generic.array.creation@13:13 compiler.warn.unchecked.generic.array.creation@15:19 compiler.warn.unchecked.generic.array.creation@17:16 compiler.warn.unchecked.generic.array.creation@22:13
import java.util.List;

class Calls {
    @SuppressWarnings("unchecked")
    static <T> void take(T... ts) {}

    void run(List<String> a, Class<String> c) {
        take(a);
        //~^ J09016 inferred-non-reifiable-element
        take(a, a);
        //~^ J09016 inferred-non-reifiable-element
        Calls.take(c);
        //~^ J09016 inferred-non-reifiable-element
        take   (a);
        //~^ J09016 inferred-non-reifiable-element
    }

    <U> void generic(U u) {
        take(u, u);
        //~^ J09016 inferred-non-reifiable-element
    }
}
