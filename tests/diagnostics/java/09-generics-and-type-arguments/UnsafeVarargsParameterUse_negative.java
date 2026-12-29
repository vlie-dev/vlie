//! tests: J09014 element-reads-only
//! expect: none
//! xlint: varargs
//! verdict: javac 27.0.1.1 accept h=98d7924140751e4a
class Holder {
    @SafeVarargs
    static <T> T first(T... xs) {
        int n = xs.length;
        for (T x : xs) {
            return x;
        }
        return n > 0 ? xs[0] : null;
    }
}
