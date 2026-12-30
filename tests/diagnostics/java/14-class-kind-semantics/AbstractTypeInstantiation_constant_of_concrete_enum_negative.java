//! tests: J14008 constant-of-enum-not-marked-abstract
//! expect: none
//! verdict: javac 27.0.1.1 accept h=0740e84aee2c0f9c
// An enum whose constant bodies override a method it implements itself is
// not abstract, so a constant without a body creates it.
enum Shape {
    CIRCLE,
    SQUARE {
        double area() {
            return 1;
        }
    };

    double area() {
        return 0;
    }
}
