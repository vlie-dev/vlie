//! tests: J07001 enum-constant-argument
//! verdict: javac 25.0.5 reject h=77a2b1cce0acbe8e compiler.err.non-static.cant.be.ref(-,kindname.variable)@4:10
enum Mode {
    FAST(speed),
//       ^ J07001 enum-constant-argument
    SLOW(Limits.MAX);

    int speed;

    Mode(int speed) {
    }
}

class Limits {
    static final int MAX = 10;
}
