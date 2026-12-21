//! tests: J14019 initializers-in-a-class-and-an-enum
//! expect: none
//! verdict: javac 25.0.5 accept h=360a55b0cf2013ab
class Settings {
    static int limit;

    static {
        limit = 3;
    }

    {
    }
}

enum Mode {
    ON;

    static {
    }
}
