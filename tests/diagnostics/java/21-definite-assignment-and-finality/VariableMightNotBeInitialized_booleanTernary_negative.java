//! tests: J21001 boolean-ternary-definite-assignment
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0fbad878493de265
class TernaryDA {
    boolean check(long x) { return x > 0; }
    long next(long s) { return s + 1; }
    long loop(long state) {
        long m, s, ns;
        if ((m = (s = state) & 127L) < 126L ? check(ns = s + 1L) : (m < 128L && (ns = next(s)) != 0L)) {
            return ns;
        }
        return 0L;
    }
}
