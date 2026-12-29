//! tests: J08001 raw-member-return-erasure
//! expect: none
//! verdict: javac 27.0.1.1 accept h=4c74748f40ef7aa2
// Near miss: a method reached through a raw type returns the erasure of its
// declared return type (JLS 4.8), so `T` reads as `CharSequence`, a raw
// `List`'s element as `Object`, and a raw `List` converts to a
// `List<String>` by unchecked conversion (JLS 5.1.9).
import java.util.List;

class Box<T extends CharSequence> {
    T plain() {
        return null;
    }

    List<String> names() {
        return null;
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Sub extends Box {
    void g() {
        CharSequence c = plain();
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f(Box b, List l) {
        CharSequence c = b.plain();
        Object o = l.get(0);
        List<String> n = b.names();
        for (Object e : b.names()) {}
        int size = l.size();
    }
}
