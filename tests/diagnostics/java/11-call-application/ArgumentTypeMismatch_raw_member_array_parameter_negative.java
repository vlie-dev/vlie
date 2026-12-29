//! tests: J11003 raw-member-array-parameter
//! expect: none
//! verdict: javac 27.0.1.1 accept h=c5bc28a5741d2745
// A member reached through a raw type has its erased type (JLS 4.8), so
// `T[]` under `T extends CharSequence` is `CharSequence[]`, which a
// `String[]` converts to by array covariance (JLS 4.10.3).
class Box<T extends CharSequence> {
    void arr(T[] ts) {}
}

class Outer<T extends CharSequence> {
    class In {
        @SuppressWarnings("unchecked")
        void many(T... ts) {}

        void arr(T[] ts) {}
    }
}

class Plain {
    void arr(CharSequence[] a) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f(Box b, Outer.In i, Plain p, Box<String> bs, Outer<String>.In is) {
        b.arr(new String[0]);
        i.arr(new String[0]);
        i.many("a", "b");
        i.many(new StringBuilder());
        p.arr(new String[0]);
        bs.arr(new String[0]);
        is.arr(new String[0]);
    }
}
