//! expect: none
//! verdict: javac 25.0.5 accept h=d7fcd8b54526d2c6
interface Constructed {
    <T extends Comparable<T>> T choose(final T value) throws Exception;
    default String build(String value) {
        final String result = (value);
        var copy = result;
        return copy;
    }
}
