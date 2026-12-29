//! tests: J11003 raw-type-generic-constructor-erased
//! expect: none
//! verdict: javac 27.0.1.1 accept h=892952d69ef2fce8
// Near miss: a raw creation calls the erasure of a generic constructor (JLS
// 4.8), so a `String` meets `<U extends T> Box(U u)` as `CharSequence`, and a
// parameterized creation infers `U` from its argument.
class Box<T extends CharSequence> {
    <U extends T> Box(U u) {}
}

class Pair<T extends CharSequence> {
    Pair(T t) {}

    <U extends CharSequence> Pair(U u, int x) {}
}

@SuppressWarnings({"rawtypes", "unchecked"})
class Use {
    void f() {
        Box a = new Box("x");
        Box<String> b = new Box<String>("y");
        Pair c = new Pair("x", 2);
        Pair<String> d = new Pair<String>(new StringBuilder(), 3);
    }
}
