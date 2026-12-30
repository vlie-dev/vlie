//! tests: J14008 constant-of-enum-marked-abstract
//! verdict: javac 27.0.1.1 reject h=f457d18b86fbd37d compiler.err.abstract.cant.be.instantiated@8:5 compiler.err.abstract.cant.be.instantiated@20:10
// An enum with a constant class body that leaves a method unimplemented is
// abstract, so a constant without a body creates an abstract class, which
// javac reports where the creation starts: the constant's name, or its
// argument list.
enum Shape {
    CIRCLE,
//~^ J14008 constant-of-enum-marked-abstract
    SQUARE {
        double area() {
            return 1;
        }
    };

    abstract double area();
}

enum Size {
    SMALL(1),
//       ^^^ J14008 constant-of-enum-marked-abstract
    LARGE(2) {
        int weight() {
            return 2;
        }
    };

    Size(int value) { }

    abstract int weight();
}
