//! tests: J21004 constant-loop-condition
//! expect: none
//! verdict: javac 27.0.1.1 accept h=40f825e56e446ff6
class Settings {
    static final boolean ON = true;

    final int retries;

    {
        while (1 > 0) {
            retries = 3;
            break;
        }
    }

    final int limit;

    {
        while (ON) {
            limit = 10;
            break;
        }
    }
}
