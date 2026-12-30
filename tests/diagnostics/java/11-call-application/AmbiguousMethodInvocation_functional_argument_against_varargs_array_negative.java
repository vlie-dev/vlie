//! tests: J11006 functional-argument-against-varargs-array
//! expect: none
//! verdict: javac 27.0.1.1 accept h=a3a66053fec9da9b
import java.util.List;
import java.util.function.Function;

// AssertJ's `AbstractObjectAssert.extracting` overloads: in the strict and
// loose phases the variable-arity one is invoked with fixed arity, so a
// lambda or a method reference meets its `Function[]`, which is no
// functional interface, and only `extracting(Function<? super ACTUAL, T>)`
// applies. spoon's `extracting(CtFieldWrite::getVariable).actual()` is the
// field reference, not a `List`.
abstract class ObjAssert<SELF extends ObjAssert<SELF, ACTUAL>, ACTUAL> {
    @SafeVarargs
    public final ListAssert extracting(Function<? super ACTUAL, ?>... extractors) {
        return null;
    }

    public <T> ObjAssert<?, T> extracting(Function<? super ACTUAL, T> extractor) {
        return null;
    }

    public ACTUAL actual() {
        return null;
    }
}

class ListAssert {
    List<?> actual() {
        return null;
    }
}

interface Ref {
    String name();
}

interface Write {
    Ref variable();
}

class Use {
    void m(ObjAssert<?, Write> x) {
        x.extracting(w -> w.variable()).actual().name();
        x.extracting(Write::variable).actual().name();
        Ref ref = x.extracting(Write::variable).actual();
        // Two extractors still take the variable-arity overload.
        List<?> both = x.extracting(Write::variable, w -> w).actual();
    }
}
