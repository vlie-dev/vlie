//! release: 15
//! tests: J27014 static-member-of-static-nested-class
//! expect: none
//! verdict: javac 27.0.1.1 accept h=9cb399db0dcdf9f5
// A static nested class, a class in an interface and an inner class's
// constant variable may have static members below release 16.
class Outer {
    static class Nested {
        static int count;

        static void reset() {}
    }

    interface Shapes {
        class Square {
            static int sides = 4;
        }
    }

    class Inner {
        static final int LIMIT = 10;
        static final String NAME = "inner";
    }
}
