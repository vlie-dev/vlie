//! expect: none
//! verdict: javac 27.0.1.1 accept h=11cae54839201e7a
package test;

class Box {
}

class Wrapper<T> {
    T get() { return null; }
}

class GenericReceiverSubst {
    void m(Wrapper<Box> w) {
        Box b = w.get();
    }
}
