//! tests: J08001 lub-of-a-raw-operand-is-raw
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e3c567a0b9120eac
// A raw type is a supertype of its class's parameterizations and no subtype of
// them (JLS 4.10.2), and all its supertypes are erased (JLS 4.8), so each least
// upper bound is raw and meets `Scale<O>` by unchecked conversion.
@SuppressWarnings({"rawtypes", "unchecked"})
class Raws<O> {
    static class Scale<T> {}

    static class Wide<X> extends Scale<String> {}

    static class Fixed extends Scale<String> {}

    static class Between<X> extends Fixed {}

    static class Child extends Between {}

    static class Grandchild extends Child {}

    static class Other extends Scale<String> {}

    static <T> T pick(T a, T b) {
        return a;
    }

    void sameClass(Wide raw, Wide<?> wildcard, Wide<Integer> integer) {
        Scale<O> a = pick(raw, wildcard);
        Scale<O> b = pick(wildcard, raw);
        Scale<O> c = pick(raw, integer);
        Scale<O> d = pick(integer, raw);
    }

    void sharedSupertype(Wide raw, Between between, Other other, Scale<String> scale) {
        Scale<O> a = pick(raw, other);
        Scale<O> b = pick(other, raw);
        Scale<O> c = pick(raw, scale);
        Scale<O> d = pick(scale, raw);
        Scale<O> e = pick(between, other);
    }

    void rawAncestor(Child child, Grandchild grandchild, Other other, Scale<String> scale) {
        Scale<O> a = pick(child, other);
        Scale<O> b = pick(other, child);
        Scale<O> c = pick(child, scale);
        Scale<O> d = pick(scale, child);
        Scale<O> e = pick(grandchild, other);
        Scale<O> f = pick(scale, grandchild);
    }
}
