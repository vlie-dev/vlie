//! tests: J29002 erased-unchecked-invocation
//! expect: none
//! xlint: cast
//! verdict: javac 27.0.1.1 accept h=29c5903f6f34aa73
// spring's `StringToEnumConverterFactory`: `Enum.valueOf(enumType, s)` with
// `enumType` a `Class<T>`, `T extends Enum` raw, is an unchecked invocation,
// because `T` meets `Enum<T>` only unchecked, so its result is the erased
// `Enum` and the cast to `T` converts it.
@SuppressWarnings({"rawtypes", "unchecked"})
class Converter<T extends Enum> {
    Class<T> enumType;

    T convert(String s) {
        return (T) Enum.valueOf(this.enumType, s);
    }

    static <U extends Enum> U named(Class<U> c, String s) {
        return (U) Enum.valueOf(c, s);
    }
}
