//! tests: J08001 diamond-argument-joins-enclosing-call
//! verdict: javac 27.0.1.1 reject h=57b32b031b4a00dd compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@28:28 compiler.err.prob.found.req(compiler.misc.inconvertible.types,-)@31:26
// A diamond passed to a generic method is solved in that method's bound set
// (JLS 15.9.3, 18.5.2): `new TypeFilter<>(Call.class)` bounds its `T` only
// from above, and `getElements`'s `E` meets it, so the call is a
// `List<Call>` (spoon's `model.getElements(new TypeFilter<>(...))`).
import java.util.List;

interface El { int pos(); }

interface Call<T> extends El { String name(); }

interface Filter<T extends El> { boolean matches(T t); }

class TypeFilter<T extends El> implements Filter<T> {
    TypeFilter(Class<? super T> type) { }

    public boolean matches(T t) { return true; }
}

interface Model {
    <E extends El> List<E> getElements(Filter<E> filter);
}

class DiamondArgument {
    void m(Model model) {
        var calls = model.getElements(new TypeFilter<>(Call.class));
        String callsText = calls;
//                         ^ J08001 diamond-argument-joins-enclosing-call
        var all = model.getElements(new TypeFilter<>(El.class));
        String allText = all;
//                       ^ J08001 diamond-argument-joins-enclosing-call
    }
}
