//! tests: J09013 source-class-through-raw-receiver
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=3b43e20baccfe7eb compiler.warn.unchecked.call.mbr.of.raw.type@38:24 compiler.warn.unchecked.call.mbr.of.raw.type@40:25 compiler.warn.unchecked.call.mbr.of.raw.type@42:19 compiler.warn.unchecked.call.mbr.of.raw.type@44:20
// A method of a source class called through a raw receiver is unchecked when
// a parameter type differs from its erasure (JLS 4.8): it names a type
// variable of the class or of the method, or has type arguments, `<?>`
// included, as javac's `Attr.checkMethod` compares them. One with plain
// parameters, or none, is no unchecked call, and neither is one a
// non-generic superinterface declares, whose view from the raw receiver is
// no raw type.
import java.util.List;

class Raw {
    interface Ref<T> { }

    interface Element {
        <E extends Element> E annotate(Ref<?> annotation);
    }

    interface Type<T> extends Element {
        <C extends Type<T>> C setSuperclass(Ref<?> superClass);

        <M> Type<T> addMethod(List<M> method);

        void put(T value);

        <M> void bare(M value);

        void name(String name);

        void none();
    }

    interface Cls<T> extends Type<T> { }

    @SuppressWarnings("rawtypes")
    void m(Cls c, Type parent, List<String> l) {
        c.setSuperclass(null);
//                     ^ J09013 source-class-through-raw-receiver
        parent.addMethod(l);
//                      ^ J09013 source-class-through-raw-receiver
        parent.put("x");
//                ^ J09013 source-class-through-raw-receiver
        parent.bare("x");
//                 ^ J09013 source-class-through-raw-receiver
        parent.name("x");
        parent.none();
        parent.annotate(null);
    }
}
