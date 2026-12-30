//! tests: J11003 captured-lower-bound
//! tests: J11003 null-to-capture
//! expect: none
//! verdict: javac 27.0.1.1 accept h=e748626d28daa84c
class Box<T> {
    void put(T t) {}
    T get() { return null; }
}

class N {
    void f(Box<? super Integer> s, Box<?> u, Box<? extends Number> e, Box<Number> n) {
        s.put(1);
        u.put(null);
        e.put(null);
        Number first = e.get();
        n.put(2);
    }
}
