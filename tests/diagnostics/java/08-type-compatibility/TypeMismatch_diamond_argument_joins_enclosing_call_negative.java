//! tests: J08001 diamond-argument-joins-enclosing-call-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=224aea1aa78ae5d5
// The diamond's type arguments are the ones the enclosing call's joint
// solve chose, so its result's members are those of `Call` and `El`, and
// a diamond nested in a diamond joins the outer creation's target.
import java.util.ArrayList;
import java.util.List;

interface El { int pos(); }

interface Call<T> extends El { String name(); }

interface Filter<T extends El> { boolean matches(T t); }

class TypeFilter<T extends El> implements Filter<T> {
    TypeFilter(Class<? super T> type) { }

    public boolean matches(T t) { return true; }
}

class Holder<T> {
    Holder(List<T> items) { }
}

interface Model {
    <E extends El> List<E> getElements(Filter<E> filter);
}

class DiamondArgumentTypes {
    void m(Model model) {
        var calls = model.getElements(new TypeFilter<>(Call.class));
        String name = calls.get(0).name();
        List<Call> typed = model.getElements(new TypeFilter<>(Call.class));
        int pos = model.getElements(new TypeFilter<>(El.class)).get(0).pos();
        Holder<String> holder = new Holder<>(new ArrayList<>());
    }
}
