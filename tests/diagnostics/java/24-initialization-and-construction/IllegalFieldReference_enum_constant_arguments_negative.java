//! tests: J24001 enum-constant-argument-reads-earlier-or-constant
//! expect: none
//! verdict: javac 27.0.1.1 accept h=b3c61ee614fd7478
// An earlier constant, a qualified constant variable, a method call and a
// field read inside the constant's class body are all allowed.
enum Level {
    LOW(1),
    MID(LOW.ordinal()),
    HIGH(Level.LIMIT),
    TOP(limit()) {
        int read() {
            return COUNT;
        }
    };

    static final int LIMIT = 3;
    static int COUNT = 1;

    Level(int value) { }

    static int limit() {
        return LIMIT;
    }

    int read() {
        return 0;
    }
}
