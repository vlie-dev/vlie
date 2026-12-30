//! tests: J10001 diamond-arguments-of-a-nested-call-record-final-types
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1f5fa567950d3fe5
// `List.of` holds two diamonds and is itself an argument of a diamond
// creation. Its recorded type is `List<Binder<Object>>` from the enclosing
// inference, never the applicability solve's type with the diamonds'
// variables still open (SPC-0570 invariant 2; micronaut's
// `DefaultRequestBinderRegistry`).
import java.util.List;

class DiamondArgumentsOfANestedCallRecordFinalTypes {
    interface Binder<T> {}

    interface Annotated<T> extends Binder<T> {}

    abstract static class Base<T> {}

    static class First<T> extends Base<T> implements Annotated<T> {}

    static class Second<T> extends Base<T> implements Annotated<T> {}

    static class Holder<T> {
        Holder(List<Binder<Object>> binders) {}
    }

    Holder<?> holder;

    void assign() {
        holder = new Holder<>(List.of(new First<>(), new Second<>()));
    }

    Holder<String> declare() {
        Holder<String> typed = new Holder<>(List.of(new First<>(), new Second<>()));
        return typed;
    }
}
