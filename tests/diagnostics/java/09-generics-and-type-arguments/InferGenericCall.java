//! expect: none
//! verdict: javac 25.0.5 accept h=b5eade3d6e4400c5
package test;

class Box {
}

class GenericCall {
    static <T> T id(T x) {
        return x;
    }

    void m() {
        Box b = new Box();
        Box r = id(b);
    }
}
