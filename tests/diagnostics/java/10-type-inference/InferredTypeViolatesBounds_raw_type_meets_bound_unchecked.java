//! tests: J10003 raw-type-meets-bound-unchecked
//! verdict: javac 27.0.1.1 reject h=fe2f515ff1d32bc5 compiler.err.cant.apply.symbol(compiler.misc.incompatible.bounds,kindname.method)@28:16
// A raw type meets a parameterized bound of its own type variable only by an
// unchecked conversion, since its supertypes are erased, and inference
// allows that conversion: `list(Property.class)` infers the raw `Property`
// for `T extends Describable<T>` (REQ-5810). A class with no `Describable`
// among its supertypes meets the bound in no way. jenkins's
// `getDescriptorList(JobProperty.class)` is the shape.
import java.util.List;

class Registry {
    interface Describable<T extends Describable<T>> {}

    interface Reconfigurable<T extends Reconfigurable<T>> extends Describable<T> {}

    abstract static class Property<J extends Number> implements Reconfigurable<Property<?>> {}

    static <T extends Describable<T>> List<T> list(Class<T> type) {
        return null;
    }

    @SuppressWarnings({"rawtypes", "unchecked"})
    static List<Object> properties() {
        return (List) list(Property.class);
    }

    static Object strings() {
        return list(String.class);
//~^ J10003 raw-type-meets-bound-unchecked
    }
}
