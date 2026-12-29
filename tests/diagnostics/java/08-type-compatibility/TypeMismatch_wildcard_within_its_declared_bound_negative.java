//! tests: J08001 wildcard-within-its-declared-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c0e596b46aafc92f
interface UseIterable<T extends Iterable<?>> {}

class Subtypes {
    static <T> T isSubtype(T sub) {
        return sub;
    }

    static UseIterable<? extends Iterable<?>> widen(UseIterable<? extends CharSequence> obj) {
        return isSubtype(obj);
    }

    static UseIterable<? extends Iterable<?>> direct(UseIterable<? extends CharSequence> obj) {
        UseIterable<? extends Iterable<?>> wide = obj;
        return wide;
    }
}
