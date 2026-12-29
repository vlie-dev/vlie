//! tests: J06005 method-found-on-type-parameter-bound
//! expect: none
//! verdict: javac 27.0.1.1 accept h=1db787406e7bf282
class Container<T> {
    T value;
    Container(T value) { this.value = value; }
    T get() { return value; }
}

class TypeParamMethodResolution {
    static <M extends Container<String>> String extract(M box) {
        return box.get(); // Should resolve to Container.get()
    }
}
