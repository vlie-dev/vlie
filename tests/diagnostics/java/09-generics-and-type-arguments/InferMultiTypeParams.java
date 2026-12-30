//! expect: none
//! verdict: javac 27.0.1.1 accept h=405114c982080ded
package test;

class Box {
}

class Pair<A, B> {
    A first;
    B second;

    static <A, B> Pair<A, B> of(A a, B b) { return null; }
}

class MultiTypeParams {
    void m() {
        Pair<Box, Box> p = Pair.of(new Box(), new Box());
        Box a = p.first;
        Box b = p.second;
    }
}
