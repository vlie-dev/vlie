//! tests: J08001 inner-class-of-parameterized-outer
//! expect: none
//! verdict: javac 27.0.1.1 accept h=04e5da326c99b472
import java.util.function.Function;

class Outer<T> {
    class Inner<U> {
        T first() { return null; }
        U second() { return null; }
        void setFirst(T t) {}
    }

    class Sub extends Inner<Long> {}

    Outer<String>.Inner<Integer> inner;

    Inner<Integer> make() { return new Inner<Integer>(); }
}

class Use {
    void field(Outer<String> o) {
        String a = o.inner.first();
        Integer b = o.inner.second();
    }

    void parameter(Outer<String>.Inner<Integer> i) {
        String a = i.first();
        Integer b = i.second();
        i.setFirst("x");
    }

    void created(Outer<String> o) {
        Outer<String>.Inner<Integer> i = o.new Inner<Integer>();
        String a = i.first();
    }

    void returned(Outer<String> o) {
        String a = o.make().first();
        Integer b = o.make().second();
    }

    void inherited(Outer<String>.Sub s) {
        String a = s.first();
        Long b = s.second();
    }

    void referenced() {
        Function<Outer<String>.Inner<Integer>, String> f = Outer.Inner::first;
    }
}
