//! tests: J11006 class-method-overrides-interface-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d7f8234402c6a273
// `Base`'s abstract `<U> List<U> wrap(U)` overrides `Source`'s `<T>
// Collection<T> wrap(T)`: a method of a class overrides the method of an
// interface the class implements (JLS 8.4.8.1), so it is the choice whatever
// the two return (JLS 15.12.2.5). `Source`'s abstract `toString()` overrides
// no method of `Object`, because an interface's method never overrides a
// class's (JLS 9.4.1), and `Object`'s concrete `toString()` is the choice.
import java.util.Collection;
import java.util.List;

class ClassMethodOverridesInterfaceMethod {
    interface Source {
        <T> Collection<T> wrap(T t);

        String toString();
    }

    abstract static class Base implements Source {
        public abstract <U> List<U> wrap(U u);
    }

    void use(Base base, Source source) {
        List<String> list = base.wrap("x");
        String s = source.toString();
    }
}
