//! tests: J13008 enum-constant-body
//! verdict: javac 27.0.1.1 reject h=001714916d03a6cb compiler.err.does.not.override.abstract@6:5
// A constant's class body is an anonymous class extending its enum, which
// javac reports at the constant's name.
enum Operation {
    PLUS {
    },
//~^^ J13008 enum-constant-body
    MINUS {
        int apply(int a) {
            return -a;
        }
    };

    abstract int apply(int a);
}
