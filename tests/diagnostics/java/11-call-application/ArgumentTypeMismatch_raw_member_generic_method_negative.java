//! tests: J11003 raw-member-generic-method
//! expect: none
//! verdict: javac 27.0.1.1 accept h=d879ed96d68820cb
// A generic method of a raw type is erased whole (JLS 4.8): `<U extends T>`
// erases to the erasure of its leftmost bound `T` (JLS 4.6), so the call
// infers nothing and checks its argument against that erasure.
import java.util.ArrayList;
import java.util.List;

class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}

    <U extends T> U get() {
        return null;
    }
}

class Outer<T extends Number> {
    class In {
        <U extends T> void put(U u) {}

        <U extends List<T>> void all(U u) {}

        void plain(T t, List<T> l) {}
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Sub extends Box {
    void g() {
        put("x");
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f(Box b, Outer.In i, List<String> ls) {
        b.put("x");
        CharSequence c = b.get();
        int n = b.get().length();
        i.put(1);
        i.all(new ArrayList());
        i.all(ls);
        i.plain(2, ls);
        i.plain(3L, new ArrayList<Object>());
    }
}
