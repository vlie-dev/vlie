//! tests: J08001 capture-of-raw-bound-meets-f-bound-unchecked
//! expect: none
//! verdict: javac 27.0.1.1 accept h=ee18b7f72d29b259
import java.util.Collection;
import java.util.EnumSet;

// spring's `CollectionFactory`: `EnumSet.noneOf(asEnumType(type))` with a
// `Class<? extends Enum>` argument infers `E` as the capture, which meets
// `E extends Enum<E>` only unchecked, so the invocation is unchecked and its
// result the erased `EnumSet`, which a `Collection<E>` takes.
class Factory {
    @SuppressWarnings({"rawtypes", "unchecked"})
    public static <E> Collection<E> create(Class<?> elementType) {
        return EnumSet.noneOf(asEnumType(elementType));
    }

    @SuppressWarnings("rawtypes")
    private static Class<? extends Enum> asEnumType(Class<?> enumType) {
        return null;
    }
}
