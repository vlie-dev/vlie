//! tests: J10003 generic-method-of-a-raw-type
//! expect: none
//! verdict: javac 27.0.1.1 accept h=35adf744b58fe2fd
// A generic method reached through a raw type is erased whole (JLS 4.8), so
// it has no type parameter whose bound an inferred type could violate.
class Box<T extends CharSequence> {
    <U extends T> void put(U u) {}
}

class Outer<T extends Number> {
    class In {
        <U extends T> void put(U u) {}
    }
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f(Box b, Outer.In i) {
        b.put("x");
        i.put(1);
    }
}
