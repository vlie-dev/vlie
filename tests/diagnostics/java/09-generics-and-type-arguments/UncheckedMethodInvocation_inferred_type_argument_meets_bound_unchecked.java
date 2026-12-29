//! tests: J09017 inferred-type-argument-meets-bound-unchecked
//! xlint: unchecked
//! verdict: javac 27.0.1.1 accept h=8b22aae06d9c5693 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@14:32 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@14:32 compiler.warn.prob.found.req(compiler.misc.unchecked.cast.to.type,-)@20:32 compiler.warn.unchecked.meth.invocation.applied(-,kindname.method)@20:32
@SuppressWarnings("rawtypes")
class Converter<T extends Enum> {
    Class<T> enumType;

    // Condition: `Enum.valueOf`'s `T extends Enum<T>` is inferred as a type
    // variable bounded by the raw `Enum`, which meets `Enum<T>` only
    // unchecked, so the invocation is unchecked and its result the erased
    // `Enum`, which the cast converts unchecked (spring's
    // `StringToEnumConverterFactory`).
    T convert(String s) {
        return (T) Enum.valueOf(this.enumType, s);
//                             ^ J09017 inferred-type-argument-meets-bound-unchecked
//                             ^ J09012 erased-invocation-to-type-variable
    }

    static <U extends Enum> U named(Class<U> c, String s) {
        return (U) Enum.valueOf(c, s);
//                             ^ J09017 inferred-type-argument-meets-bound-unchecked
//                             ^ J09012 erased-invocation-to-type-variable
    }

    // Near miss: `E extends Enum<E>` meets the bound as declared.
    static <E extends Enum<E>> E checked(Class<E> c, String s) {
        return Enum.valueOf(c, s);
    }
}
