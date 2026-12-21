//! tests: J19007 initializer-bodies-break
//! xlint: fallthrough
//! expect: none
//! verdict: javac 25.0.5 accept h=255a836649d56f37
class BreakInInitializers {
    static int s;

    static Runnable shared = () -> {
        switch (s) {
            case 1:
                s = 2;
                break;
            case 2:
                s = 3;
        }
    };

    static {
        switch (s) {
            case 1:
                s = 2;
                break;
            case 2:
                s = 3;
        }
    }
}
